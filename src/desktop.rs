use crate::media::{self, Batch, Dest, Group, Stop, Tools};
use serde_json::{json, Value};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::Duration,
};
use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
    window::{Icon, Theme, WindowBuilder},
};
use wry::{DragDropEvent, WebContext, WebView, WebViewBuilder};
enum Msg {
    Action(Value),
    Import(Vec<PathBuf>),
    Scan(PathBuf, media::Result<(Vec<PathBuf>, usize)>),
    Push(Value),
    End,
}
type Proxy = EventLoopProxy<Msg>;
fn push(p: &Proxy, v: Value) {
    let _ = p.send_event(Msg::Push(v));
}
fn display(w: &WebView, v: Value) {
    let _ = w.evaluate_script(&format!("window.receive?.({v})"));
}
#[derive(Clone)]
struct Job {
    path: PathBuf,
    dest: Dest,
}
struct Session {
    next: u64,
    jobs: HashMap<u64, Job>,
    paths: HashSet<PathBuf>,
    pending: HashMap<u64, (PathBuf, Vec<PathBuf>)>,
    out: Option<PathBuf>,
    busy: bool,
    closing: bool,
    stop: Stop,
    pause: Stop,
}
impl Session {
    fn id(&mut self) -> u64 {
        self.next += 1;
        self.next
    }
    fn add(&mut self, files: Vec<PathBuf>, dest: Dest, group: Option<&Path>) -> Vec<Value> {
        let mut rows = vec![];
        for path in files {
            let Ok(m) = path.metadata() else { continue };
            if !m.is_file() || !self.paths.insert(path.clone()) {
                continue;
            }
            let id = self.id();
            rows.push(json!({"id":id,"name":path.file_name().unwrap_or_default().to_string_lossy(),"path":path,"size":m.len(),"group":group,"dest":match &dest{Dest::Replace=>"Replace original",Dest::Sibling(_)=>"New folder",_=>"Individual file"}}));
            self.jobs.insert(
                id,
                Job {
                    path,
                    dest: dest.clone(),
                },
            );
        }
        rows
    }
    fn start(&mut self, v: &Value, p: &Proxy) {
        if self.busy {
            return;
        }
        let mut seen = HashSet::new();
        let jobs: Vec<_> = v["ids"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|i| {
                let id = i.as_u64()?;
                if !seen.insert(id) {
                    return None;
                }
                let mut j = self.jobs.get(&id)?.clone();
                if matches!(j.dest, Dest::Files(_)) {
                    j.dest = Dest::Files(self.out.clone())
                }
                Some((id, j))
            })
            .collect();
        if jobs.is_empty() {
            push(p, json!({"type":"end"}));
            return;
        }
        self.busy = true;
        self.stop = Arc::new(AtomicBool::new(false));
        self.pause = Arc::new(AtomicBool::new(false));
        let stop = self.stop.clone();
        let pause = self.pause.clone();
        let p = p.clone();
        let slow = v["mode"] == "slow";
        let cpu = v["cpu"] == true;
        thread::spawn(move || {
            match Tools::find().and_then(|t| Batch::discover(t, slow, cpu, &stop)) {
                Err(e) => {
                    if !stop.load(Ordering::Acquire) {
                        push(&p, json!({"type":"error","message":e}))
                    }
                }
                Ok(mut batch) => {
                    for (id, j) in jobs {
                        while pause.load(Ordering::Acquire) && !stop.load(Ordering::Acquire) {
                            thread::sleep(Duration::from_millis(80))
                        }
                        if stop.load(Ordering::Acquire) {
                            break;
                        }
                        let emit =
                            |data: Value| push(&p, json!({"type":"job","id":id,"data":data}));
                        emit(json!({"stage":"Reading video","pct":0}));
                        let data=batch.encode(&j.path,&j.dest,&stop,emit).unwrap_or_else(|e|json!({"stage":if stop.load(Ordering::Acquire){"Cancelled"}else{"Failed"},"error":e}));
                        push(&p, json!({"type":"done","id":id,"data":data}));
                    }
                }
            }
            let _ = p.send_event(Msg::End);
        });
    }
}
fn hardware(p: Proxy) {
    thread::spawn(move || {
        let t = Tools::find();
        push(
            &p,
            json!({"type":"tools","ok":t.is_ok(),"detail":t.map(|t|t.ffmpeg.display().to_string()).unwrap_or_else(|e|e)}),
        );
        let Some(win) = std::env::var_os("WINDIR") else {
            return;
        };
        let shell = PathBuf::from(win).join("System32/WindowsPowerShell/v1.0/powershell.exe");
        let script="[Console]::OutputEncoding=[System.Text.UTF8Encoding]::new($false); @{gpu=@(Get-CimInstance Win32_VideoController | Select-Object -ExpandProperty Name);ram=(Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory} | ConvertTo-Json -Compress";
        if let Ok(out) = media::cmd(&shell)
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .output()
        {
            if let Ok(v) = serde_json::from_slice::<Value>(&out.stdout) {
                push(&p, json!({"type":"hardware","data":v}));
            }
        }
    });
}
fn asset(path: &str) -> (&'static str, &'static [u8]) {
    match path {
        "/" | "/index.html" => (
            "text/html; charset=utf-8",
            include_bytes!("../ui/index.html"),
        ),
        "/style.css" => ("text/css", include_bytes!("../ui/style.css")),
        "/glass.js" => ("text/javascript", include_bytes!("../ui/glass.js")),
        "/app.js" => ("text/javascript", include_bytes!("../ui/app.js")),
        "/fonts/Lora.ttf" => ("font/ttf", include_bytes!("../ui/fonts/Lora.ttf")),
        "/fonts/Poppins.ttf" => ("font/ttf", include_bytes!("../ui/fonts/Poppins.ttf")),
        "/fonts/Poppins-Medium.ttf" => {
            ("font/ttf", include_bytes!("../ui/fonts/Poppins-Medium.ttf"))
        }
        _ => ("text/plain", b""),
    }
}
pub fn open() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let ev = EventLoopBuilder::<Msg>::with_user_event().build();
    let p = ev.create_proxy();
    let ip = p.clone();
    let dp = p.clone();
    // Leave room for the taskbar and title bar on small and scaled displays.
    let initial_size = ev
        .primary_monitor()
        .map(|monitor| {
            let screen = monitor.size().to_logical::<f64>(monitor.scale_factor());
            LogicalSize::new(
                (screen.width * 0.92).clamp(360., 1160.),
                (screen.height * 0.84).clamp(320., 800.),
            )
        })
        .unwrap_or(LogicalSize::new(900., 600.));
    let window = WindowBuilder::new()
        .with_title("Framefold  |  Video compressor")
        .with_theme(Some(Theme::Dark))
        .with_window_icon(
            Icon::from_rgba(include_bytes!("../assets/icon.rgba").to_vec(), 64, 64).ok(),
        )
        .with_inner_size(initial_size)
        .with_min_inner_size(LogicalSize::new(360., 320.))
        .build(&ev)?;
    let mut context = WebContext::new(
        std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("Framefold/WebView")),
    );
    let w = WebViewBuilder::new_with_web_context(&mut context)
        .with_custom_protocol("framefold".into(), |_, req| {
            let (m, b) = asset(req.uri().path());
            wry::http::Response::builder()
                .status(if b.is_empty() { 404 } else { 200 })
                .header("Content-Type", m)
                .header("Cache-Control", "no-store")
                .body(Cow::Borrowed(b))
                .unwrap()
        })
        .with_navigation_handler(|url| {
            url == "about:blank"
                || [
                    "http://framefold.localhost/",
                    "https://framefold.localhost/",
                    "framefold://localhost/",
                ]
                .iter()
                .any(|s| url == *s || url == format!("{s}index.html"))
        })
        .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
        .with_drag_drop_handler(move |e| {
            match e {
                DragDropEvent::Drop { paths, .. } => {
                    push(&dp, json!({"type":"drag","on":false}));
                    let _ = dp.send_event(Msg::Import(paths));
                }
                DragDropEvent::Enter { .. } => push(&dp, json!({"type":"drag","on":true})),
                DragDropEvent::Leave => push(&dp, json!({"type":"drag","on":false})),
                _ => (),
            }
            true
        })
        .with_ipc_handler(move |req| {
            if let Ok(v) = serde_json::from_str(req.body()) {
                let _ = ip.send_event(Msg::Action(v));
            }
        })
        .with_url("framefold://localhost/index.html")
        .build(&window)?;
    let mut s = Session {
        next: 0,
        jobs: HashMap::new(),
        paths: HashSet::new(),
        pending: HashMap::new(),
        out: None,
        busy: false,
        closing: false,
        stop: Arc::new(false.into()),
        pause: Arc::new(false.into()),
    };
    let mut initial = Some(std::env::args_os().skip(1).map(PathBuf::from).collect());
    let gpu_monitor = std::sync::Once::new();
    ev.run(move |event, _, flow| {
        *flow = ControlFlow::Wait;
        let _keep_window_alive = &window;
        match event {
            Event::WindowEvent {event: WindowEvent::CloseRequested, ..} => {
                if s.busy { s.closing = true; s.stop.store(true, Ordering::Release); }
                else { *flow = ControlFlow::Exit; }
            }
            Event::UserEvent(Msg::Push(value)) => display(&w, value),
            Event::UserEvent(Msg::End) => {
                s.busy = false;
                display(&w, json!({"type":"end"}));
                if s.closing { *flow=ControlFlow::Exit; }
            }
            Event::UserEvent(Msg::Import(paths)) => {
                let mut files = Vec::new();
                for path in paths {
                    let path = if path.is_absolute() {path} else {std::env::current_dir().unwrap_or_default().join(path)};
                    if path.is_dir() {
                        display(&w, json!({"type":"notice","message":"Scanning folder…"}));
                        let proxy = p.clone();
                        thread::spawn(move || {
                            let result = media::scan(&path);
                            let _ = proxy.send_event(Msg::Scan(path,result));
                        });
                    } else { files.push(path); }
                }
                if !files.is_empty() {
                    let rows = s.add(files, Dest::Files(None), None);
                    display(&w, json!({"type":"add","rows":rows}));
                }
            }
            Event::UserEvent(Msg::Scan(root,result)) => match result {
                Ok((files, skipped)) if !files.is_empty() => {
                    let id = s.id();
                    let name = root.file_name().unwrap_or_default().to_string_lossy();
                    display(&w, json!({"type":"folder","id":id,"root":root,"name":name,
                        "canCopy":root.file_name().is_some(),"count":files.len(),"skip":skipped}));
                    s.pending.insert(id,(root,files));
                }
                Ok((_,skipped)) => {
                    let message = format!("No videos found in {}. {skipped} linked or unreadable entries skipped.", root.display());
                    display(&w, json!({"type":"notice","message":message}));
                }
                Err(e) => display(&w,json!({"type":"error","message":e})),
            },
            Event::UserEvent(Msg::Action(v)) => match v["action"].as_str().unwrap_or("") {
                "ready" => {
                    gpu_monitor.call_once(|| {
                        let proxy = p.clone();
                        thread::spawn(move || crate::gpu::monitor(|percent|
                            proxy.send_event(Msg::Push(json!({"type":"gpuUsage","percent":percent}))).is_ok()));
                    });
                    hardware(p.clone());
                    if let Some(paths)=initial.take() {let _=p.send_event(Msg::Import(paths));}
                }
                "files" => {
                    if let Some(files)=rfd::FileDialog::new().add_filter("Videos",media::EXT).add_filter("All files",&["*"]).pick_files() {
                        let _=p.send_event(Msg::Import(files));
                    }
                }
                "folder" => {
                    if let Some(dir)=rfd::FileDialog::new().pick_folder() {let _=p.send_event(Msg::Import(vec![dir]));}
                }
                "accept" | "dismiss" => {
                    if let Some((root, files))=v["id"].as_u64().and_then(|id|s.pending.remove(&id)) {
                        if v["action"]=="accept" {
                            let dest = if v["replace"]==true {Dest::Replace} else {Dest::Sibling(Arc::new(Group::new(root.clone())))};
                            let rows = s.add(files,dest,Some(&root));
                            display(&w, json!({"type":"add","rows":rows}));
                        }
                    }
                }
                "start" => s.start(&v,&p),
                "pause" => s.pause.store(v["on"]==true, Ordering::Release),
                "cancel" => s.stop.store(true, Ordering::Release),
                "output" if !s.busy => {
                    if v["reset"]==true {s.out=None;}
                    else if let Some(dir)=rfd::FileDialog::new().set_title("Individual file output").pick_folder() {s.out=Some(dir);}
                    display(&w,json!({"type":"output","path":s.out}));
                }
                "remove" if !s.busy => {
                    if let Some(job)=v["id"].as_u64().and_then(|id|s.jobs.remove(&id)){s.paths.remove(&job.path);}
                }
                "refresh" => hardware(p.clone()),
                _=>(),
            },
            _=>(),
        }
    })
}
