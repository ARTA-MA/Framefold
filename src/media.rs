//! Encoder choice, media verification, and atomic publication.
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    ffi::OsStr,
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    thread,
    time::Duration,
};
use tempfile::{Builder, NamedTempFile};
pub type Result<T> = std::result::Result<T, String>;
pub type Stop = Arc<AtomicBool>;
pub const EXT: &[&str] = &[
    "mp4", "mkv", "mov", "m4v", "avi", "webm", "mxf", "m2ts", "mts", "ts", "wmv", "mpeg", "mpg",
    "vob", "3gp", "flv", "ogv", "asf", "ivf", "y4m", "m2v", "m2t", "3g2", "divx", "f4v", "vro",
];
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn linked(m: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        m.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        m.file_type().is_symlink()
    }
}
pub fn scan(root: &Path) -> Result<(Vec<PathBuf>, usize)> {
    let m = fs::symlink_metadata(root).map_err(err)?;
    if linked(&m) || !m.is_dir() {
        return Err("Choose a regular directory. Linked folders are skipped.".into());
    }
    let (mut dirs, mut files, mut skipped) = (vec![root.to_owned()], vec![], 0);
    while let Some(dir) = dirs.pop() {
        let entries = match fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) if dir == root => return Err(err(e)),
            Err(_) => {
                skipped += 1;
                continue;
            }
        };
        for e in entries {
            let Ok(e) = e else {
                skipped += 1;
                continue;
            };
            let p = e.path();
            let Ok(m) = fs::symlink_metadata(&p) else {
                skipped += 1;
                continue;
            };
            if linked(&m) {
                skipped += 1;
                continue;
            }
            if m.is_dir() {
                dirs.push(p)
            } else if m.is_file()
                && !e.file_name().to_string_lossy().starts_with(".framefold-")
                && p.extension()
                    .and_then(OsStr::to_str)
                    .is_some_and(|x| EXT.iter().any(|s| s.eq_ignore_ascii_case(x)))
            {
                files.push(p)
            }
        }
    }
    files.sort();
    Ok((files, skipped))
}
pub fn cmd(p: &Path) -> Command {
    let mut c = Command::new(p);
    c.stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x08000000);
    }
    c
}
#[derive(Clone)]
pub struct Tools {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
}
impl Tools {
    pub fn find() -> Result<Self> {
        let exe = std::env::current_exe().map_err(err)?;
        let dir = std::env::var_os("FRAMEFOLD_BIN_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| exe.parent().unwrap().to_owned());
        let path = std::env::var_os("PATH").unwrap_or_default();
        let locate = |name: &str, first: &Path| {
            std::iter::once(first.to_owned()).chain(std::env::split_paths(&path).filter(|p|p.is_absolute())).map(|p|p.join(format!("{name}{}",std::env::consts::EXE_SUFFIX))).find(|p|p.is_file()).ok_or_else(||format!("Cannot find {name}. Put ffmpeg and ffprobe beside Framefold or add their bin directory to PATH."))
        };
        let ffmpeg = locate("ffmpeg", &dir)?;
        let ffprobe = locate("ffprobe", ffmpeg.parent().unwrap())?;
        Ok(Self { ffmpeg, ffprobe })
    }
}
fn check_stop(stop: &Stop) -> Result<()> {
    if stop.load(Ordering::Acquire) {
        Err("Cancelled".into())
    } else {
        Ok(())
    }
}
fn run(c: &mut Command, stop: &Stop, mut line: impl FnMut(&str)) -> Result<()> {
    check_stop(stop)?;
    let mut child = c
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(err)?;
    let out = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let (tx, rx) = mpsc::channel();
    let read = thread::spawn(move || {
        for l in BufReader::new(out)
            .lines()
            .map_while(std::result::Result::ok)
        {
            if tx.send(l).is_err() {
                break;
            }
        }
    });
    let errors = thread::spawn(move || {
        let mut buf = [0; 4096];
        let mut tail = vec![];
        while let Ok(n) = stderr.read(&mut buf) {
            if n == 0 {
                break;
            }
            tail.extend_from_slice(&buf[..n]);
            if tail.len() > 12288 {
                tail.drain(..tail.len() - 8192);
            }
        }
        String::from_utf8_lossy(&tail).into_owned()
    });
    let status = loop {
        if stop.load(Ordering::Acquire) {
            let _ = child.kill();
            break child.wait();
        }
        for s in rx.try_iter() {
            line(&s)
        }
        match child.try_wait() {
            Ok(Some(s)) => break Ok(s),
            Ok(None) => thread::sleep(Duration::from_millis(60)),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(e);
            }
        }
    };
    let _ = read.join();
    for s in rx {
        line(&s)
    }
    let message = errors.join().unwrap_or_default();
    check_stop(stop)?;
    if status.map_err(err)?.success() {
        Ok(())
    } else {
        Err(if message.trim().is_empty() {
            "FFmpeg exited unsuccessfully.".into()
        } else {
            message.trim().to_owned()
        })
    }
}
#[derive(Clone)]
pub enum Dest {
    Files(Option<PathBuf>),
    Replace,
    Sibling(Arc<Group>),
}
pub struct Group {
    root: PathBuf,
    dir: Mutex<Option<PathBuf>>,
}
impl Group {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            dir: Mutex::new(None),
        }
    }
    fn directory(&self, input: &Path) -> Result<PathBuf> {
        let rel = input
            .parent()
            .and_then(|p| p.strip_prefix(&self.root).ok())
            .ok_or("File outside folder")?;
        let mut lock = self.dir.lock().map_err(err)?;
        if lock.is_none() {
            for i in 1..100000 {
                let mut n = self
                    .root
                    .file_name()
                    .ok_or("Drive root has no sibling folder")?
                    .to_owned();
                n.push(" compressed");
                if i > 1 {
                    n.push(format!(" ({i})"))
                }
                let p = self.root.with_file_name(n);
                match fs::create_dir(&p) {
                    Ok(()) => {
                        *lock = Some(p);
                        break;
                    }
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(e) => return Err(err(e)),
                }
            }
        }
        let mut p = lock.as_ref().ok_or("No free folder name")?.clone();
        fn regular(p: &Path) -> Result<()> {
            let m = fs::symlink_metadata(p).map_err(err)?;
            if m.is_dir() && !linked(&m) {
                Ok(())
            } else {
                Err("Output folder changed or is linked".into())
            }
        }
        regular(&p)?;
        for c in rel.components() {
            let std::path::Component::Normal(n) = c else {
                return Err("Invalid subfolder".into());
            };
            p.push(n);
            if let Err(e) = fs::create_dir(&p) {
                if e.kind() != io::ErrorKind::AlreadyExists {
                    return Err(err(e));
                }
                regular(&p)?
            }
        }
        Ok(p)
    }
}
fn temporary(dir: &Path) -> Result<NamedTempFile> {
    Builder::new()
        .prefix(".framefold-")
        .suffix(".part.mkv")
        .tempfile_in(dir)
        .map_err(err)
}
fn publish(mut t: NamedTempFile, wanted: &Path) -> Result<PathBuf> {
    t.as_file().sync_all().map_err(err)?;
    for i in 1..100000 {
        let mut n = wanted.file_stem().ok_or("Invalid filename")?.to_owned();
        if i > 1 {
            n.push(format!(" ({i})"))
        }
        if let Some(ext) = wanted.extension() {
            n.push(".");
            n.push(ext)
        }
        let path = wanted.with_file_name(n);
        match t.persist_noclobber(&path) {
            Ok(_) => return Ok(path),
            Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => t = e.file,
            Err(e) => return Err(err(e.error)),
        }
    }
    Err("No free output filename".into())
}
struct Probe {
    tracks: Vec<Value>,
    duration: f64,
    chapters: usize,
}
impl Probe {
    fn read(t: &Tools, p: &Path, stop: &Stop) -> Result<Self> {
        let mut raw = String::new();
        run(cmd(&t.ffprobe).args(["-v","error","-show_entries","format=duration:stream=index,codec_name,codec_type,pix_fmt,width,height,color_transfer:stream_disposition=attached_pic:chapter=id","-of","json","-i"]).arg(p),stop,|s|raw.push_str(s))?;
        let v: Value = serde_json::from_str(&raw).map_err(err)?;
        let probe = Self {
            tracks: v["streams"].as_array().cloned().unwrap_or_default(),
            duration: v["format"]["duration"]
                .as_str()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0.),
            chapters: v["chapters"].as_array().map_or(0, Vec::len),
        };
        if probe.videos().next().is_none() {
            return Err("No video track found.".into());
        }
        Ok(probe)
    }
    fn videos(&self) -> impl Iterator<Item = &Value> {
        self.tracks.iter().filter(|s| {
            s["codec_type"] == "video" && s["disposition"]["attached_pic"].as_u64() != Some(1)
        })
    }
    fn count(&self, k: &str) -> usize {
        self.tracks.iter().filter(|s| s["codec_type"] == k).count()
    }
    fn matches(&self, o: &Self) -> bool {
        self.chapters == o.chapters
            && self.videos().count() == o.videos().count()
            && ["audio", "subtitle", "attachment"]
                .iter()
                .all(|k| self.count(k) == o.count(k))
            && self
                .videos()
                .zip(o.videos())
                .all(|(a, b)| !deep(a) || deep(b))
            && (self.duration <= 0.
                || (self.duration - o.duration).abs() <= (self.duration * 0.001).max(1.))
    }
}
fn deep(s: &Value) -> bool {
    let pix = s["pix_fmt"].as_str().unwrap_or("");
    ["10", "12", "14", "16", "48", "64"]
        .iter()
        .any(|x| pix.contains(x))
        || matches!(
            s["color_transfer"].as_str(),
            Some("arib-std-b67" | "smpte2084")
        )
}
fn pix(enc: &str, ten: bool) -> &'static str {
    match (enc.starts_with("lib"), ten) {
        (true, true) => "yuv420p10le",
        (true, false) => "yuv420p",
        (false, true) => "p010le",
        _ => "nv12",
    }
}
fn options(enc: &str, slow: bool, wide: bool) -> Vec<&str> {
    let mut a = vec!["-c:v", enc];
    if enc.ends_with("_nvenc") {
        a.extend([
            "-preset",
            if slow { "p7" } else { "p1" },
            "-tune",
            "hq",
            "-rc",
            "vbr",
            "-cq",
            if enc.starts_with("av1") { "32" } else { "26" },
            "-b:v",
            "0",
            "-multipass",
            if slow { "fullres" } else { "disabled" },
        ]);
        if slow {
            a.extend([
                "-rc-lookahead",
                if wide { "8" } else { "24" },
                "-spatial-aq",
                "1",
            ])
        }
    } else if enc.ends_with("_qsv") {
        a.extend([
            "-preset",
            if slow { "veryslow" } else { "veryfast" },
            "-global_quality",
            "26",
        ])
    } else if enc.ends_with("_amf") {
        let qp = if enc.starts_with("av1") { "95" } else { "26" };
        a.extend([
            "-quality",
            if slow { "quality" } else { "speed" },
            "-rc",
            "cqp",
            "-qp_i",
            qp,
            "-qp_p",
            qp,
        ])
    } else if enc == "libsvtav1" {
        a.extend(["-preset", if slow { "6" } else { "10" }, "-crf", "32"])
    } else {
        a.extend([
            "-preset",
            if slow { "slow" } else { "veryfast" },
            "-crf",
            if enc == "libx265" { "27" } else { "24" },
        ])
    }
    a
}
pub struct Batch {
    tools: Tools,
    slow: bool,
    order: Vec<&'static str>,
    checks: HashMap<(&'static str, bool), Result<()>>,
}
impl Batch {
    pub fn discover(tools: Tools, slow: bool, cpu: bool, stop: &Stop) -> Result<Self> {
        let mut names = HashSet::new();
        run(
            cmd(&tools.ffmpeg).args(["-hide_banner", "-encoders"]),
            stop,
            |s| {
                let mut t = s.split_whitespace();
                if t.next().is_some_and(|s| s.starts_with('V')) {
                    if let Some(n) = t.next() {
                        names.insert(n.to_owned());
                    }
                }
            },
        )?;
        let mut order = vec![];
        if !cpu {
            order.extend([
                "av1_nvenc",
                "av1_qsv",
                "av1_amf",
                "hevc_nvenc",
                "hevc_qsv",
                "hevc_amf",
                "h264_nvenc",
                "h264_qsv",
                "h264_amf",
            ])
        }
        order.extend(if slow {
            ["libx265", "libsvtav1", "libx264"]
        } else {
            ["libx264", "libx265", "libsvtav1"]
        });
        order.retain(|s| names.contains(*s));
        if order.is_empty() {
            return Err(
                "No supported encoder. Install a full FFmpeg build with libx264 or libx265.".into(),
            );
        }
        Ok(Self {
            tools,
            slow,
            order,
            checks: HashMap::new(),
        })
    }
    fn check(&mut self, n: &'static str, ten: bool, stop: &Stop) -> Result<()> {
        if ten && n.starts_with("h264_") {
            return Err("8-bit hardware profile".into());
        }
        if let Some(r) = self.checks.get(&(n, ten)) {
            return r.clone();
        }
        let fmt = pix(n, ten);
        let r = run(
            cmd(&self.tools.ffmpeg)
                .args([
                    "-v",
                    "error",
                    "-nostdin",
                    "-f",
                    "lavfi",
                    "-i",
                    &format!("color=s=320x192:r=25,format={fmt}"),
                    "-frames:v",
                    "2",
                ])
                .args(options(n, self.slow, false))
                .args(["-pix_fmt", fmt, "-f", "null", "-"]),
            stop,
            |_| {},
        );
        check_stop(stop)?;
        self.checks.insert((n, ten), r.clone());
        r
    }
    pub fn encode(
        &mut self,
        input: &Path,
        dest: &Dest,
        stop: &Stop,
        mut event: impl FnMut(Value),
    ) -> Result<Value> {
        check_stop(stop)?;
        let replace = matches!(dest, Dest::Replace);
        let mut open = fs::OpenOptions::new();
        open.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            open.share_mode(1 | 4);
        }
        let guard = same_file::Handle::from_file(open.open(input).map_err(err)?).map_err(err)?;
        let m = guard.as_file().metadata().map_err(err)?;
        let before = m.len();
        let modified = m.modified().map_err(err)?;
        let verify = || -> Result<()> {
            let m = fs::symlink_metadata(input).map_err(err)?;
            if linked(&m)
                || m.len() != before
                || m.modified().map_err(err)? != modified
                || same_file::Handle::from_path(input).map_err(err)? != guard
            {
                return Err("Source changed during compression. Original retained.".into());
            }
            Ok(())
        };
        let info = Probe::read(&self.tools, input, stop)?;
        if replace
            && (info.count("video") != info.videos().count()
                || info.count("data") > 0
                || info.count("unknown") > 0)
        {
            return Err(
                "This source has auxiliary tracks that cannot be preserved. Choose a new folder."
                    .into(),
            );
        }
        let dir = match dest {
            Dest::Files(Some(p)) => p.clone(),
            Dest::Sibling(g) => g.directory(input)?,
            _ => input.parent().ok_or("Missing source folder")?.to_owned(),
        };
        let temp = temporary(&dir)?;
        let mut errors = vec![];
        let mut used = None;
        for enc in self.order.clone() {
            check_stop(stop)?;
            event(json!({"stage":"Checking encoder"}));
            if let Err(e) = self.check(enc, info.videos().any(deep), stop) {
                errors.push(format!("{enc}: {e}"));
                continue;
            }
            event(json!({"stage":"Encoding","encoder":enc,"pct":0}));
            let mut c = cmd(&self.tools.ffmpeg);
            c.args([
                "-hide_banner",
                "-nostdin",
                "-v",
                "error",
                "-xerror",
                "-nostats",
                "-progress",
                "pipe:1",
                "-y",
                "-i",
            ])
            .arg(input)
            .args([
                "-map",
                "0:V",
                "-map",
                "0:a?",
                "-map",
                "0:s?",
                "-map",
                "0:t?",
                "-map_metadata",
                "0",
                "-map_chapters",
                "0",
                "-c",
                "copy",
            ])
            .args(options(
                enc,
                self.slow,
                info.videos()
                    .any(|v| v["width"].as_u64().unwrap_or(0) > 4096),
            ));
            for (i, v) in info.videos().enumerate() {
                c.args([
                    format!("-pix_fmt:v:{i}"),
                    pix(enc, deep(v)).into(),
                    format!("-filter:v:{i}"),
                    "pad=ceil(iw/2)*2:ceil(ih/2)*2".into(),
                    format!("-fps_mode:v:{i}"),
                    "passthrough".into(),
                ]);
            }
            for (i, s) in info
                .tracks
                .iter()
                .filter(|s| s["codec_type"] == "subtitle")
                .enumerate()
            {
                if matches!(
                    s["codec_name"].as_str(),
                    Some("mov_text" | "text" | "webvtt")
                ) {
                    c.args([format!("-c:s:{i}"), "srt".into()]);
                }
            }
            c.args(["-f", "matroska"]).arg(temp.path());
            let (mut secs, mut fps, mut speed, mut bytes) = (0., 0., 0., 0u64);
            let result = run(&mut c, stop, |s| {
                if let Some((k, v)) = s.split_once('=') {
                    match k {
                        "out_time_us" => secs = v.parse::<f64>().unwrap_or(0.) / 1e6,
                        "speed" => {
                            speed = v.trim().trim_end_matches('x').parse::<f64>().unwrap_or(0.)
                        }
                        "fps" => fps = v.parse::<f64>().unwrap_or(0.),
                        "total_size" => bytes = v.parse().unwrap_or(0),
                        "progress" => event(
                            json!({"stage":"Encoding","encoder":enc,"pct":if info.duration>0.{(secs*100./info.duration).clamp(0.,99.8)}else{0.},"fps":fps,"speed":speed,"bytes":bytes,"eta":if speed>0.{Some(((info.duration-secs)/speed).max(0.))}else{None}}),
                        ),
                        _ => (),
                    }
                }
            });
            if let Err(e) = result {
                errors.push(format!("{enc}: {e}"));
                continue;
            }
            event(json!({"stage":"Checking output"}));
            if !info.matches(&Probe::read(&self.tools, temp.path(), stop)?) {
                return Err(
                    "Output failed its track, bit depth, chapter or duration check.".into(),
                );
            }
            used = Some(enc);
            break;
        }
        check_stop(stop)?;
        let enc = used.ok_or_else(|| errors.join("\n\n"))?;
        let after = temp.as_file().metadata().map_err(err)?.len();
        if after == 0 {
            return Err("Empty output".into());
        }
        let name = input.file_name().ok_or("Missing filename")?;
        let wanted = dir.join(name).with_extension("mkv");
        let (stage, out, bytes) = if after >= before {
            drop(temp);
            if matches!(dest, Dest::Sibling(_)) {
                event(json!({"stage":"Copying original"}));
                let mut copy = temporary(&dir)?;
                let mut source = fs::File::open(input).map_err(err)?;
                let mut buf = vec![0; 1024 * 1024];
                loop {
                    check_stop(stop)?;
                    let n = source.read(&mut buf).map_err(err)?;
                    if n == 0 {
                        break;
                    }
                    copy.write_all(&buf[..n]).map_err(err)?;
                }
                verify()?;
                check_stop(stop)?;
                ("Original copied", publish(copy, &dir.join(name))?, before)
            } else {
                ("Already compact", input.to_owned(), before)
            }
        } else {
            if replace {
                event(json!({"stage":"Verifying replacement"}));
                run(
                    cmd(&self.tools.ffmpeg)
                        .args(["-v", "error", "-nostdin", "-xerror", "-i"])
                        .arg(temp.path())
                        .args(["-map", "0:V", "-map", "0:a?", "-f", "null", "-"]),
                    stop,
                    |_| {},
                )?
            }
            check_stop(stop)?;
            verify()?;
            temp.as_file().sync_all().map_err(err)?;
            let out = if replace
                && input
                    .extension()
                    .and_then(OsStr::to_str)
                    .is_some_and(|s| s.eq_ignore_ascii_case("mkv"))
            {
                temp.persist(input).map_err(err)?;
                input.to_owned()
            } else {
                let out = publish(temp, &wanted)?;
                if replace {
                    verify()?;
                    remove_verified(input, &guard).map_err(|e| {
                        format!(
                            "Saved {}. The original could not be removed. {e}",
                            out.display()
                        )
                    })?
                }
                out
            };
            ("Compressed", out, after)
        };
        Ok(json!({"stage":stage,"output":out,"size":before,"after":bytes,"encoder":enc,"pct":100}))
    }
}
#[cfg(not(windows))]
fn remove_verified(input: &Path, _: &same_file::Handle) -> Result<()> {
    fs::remove_file(input).map_err(err)
}
#[cfg(windows)]
fn remove_verified(p: &Path, guard: &same_file::Handle) -> Result<()> {
    use std::ffi::c_void;
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    #[link(name = "kernel32")]
    extern "system" {
        fn SetFileInformationByHandle(
            h: *mut c_void,
            class: i32,
            info: *const u8,
            size: u32,
        ) -> i32;
    }
    let f = fs::OpenOptions::new()
        .read(true)
        .access_mode(0x10080)
        .share_mode(7)
        .open(p)
        .map_err(err)?;
    if same_file::Handle::from_file(f.try_clone().map_err(err)?).map_err(err)? != *guard {
        return Err("Source identity changed".into());
    }
    if unsafe { SetFileInformationByHandle(f.as_raw_handle(), 4, &1, 1) } == 0 {
        Err(err(io::Error::last_os_error()))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn folder_tree_and_collisions() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("Trip");
        let sub = root.join("Day 1");
        fs::create_dir_all(&sub).unwrap();
        for n in ["clip.MP4", "notes.txt", ".framefold-t.part.mkv"] {
            fs::write(sub.join(n), b"data").unwrap();
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(&root, sub.join("cycle")).unwrap();
        let (files, _) = scan(&root).unwrap();
        assert_eq!(files, [sub.join("clip.MP4")]);
        fs::create_dir(t.path().join("Trip compressed")).unwrap();
        let g = Group::new(root);
        let folder = g.directory(&files[0]).unwrap();
        assert_eq!(folder, t.path().join("Trip compressed (2)").join("Day 1"));
        assert_eq!(g.directory(&files[0]).unwrap(), folder);
        let wanted = folder.join("clip.mkv");
        fs::write(&wanted, b"existing").unwrap();
        let mut temp = temporary(&folder).unwrap();
        temp.write_all(b"new").unwrap();
        let out = publish(temp, &wanted).unwrap();
        assert_eq!(out.file_name().unwrap(), "clip (2).mkv");
        assert_eq!(fs::read(wanted).unwrap(), b"existing");
    }
    #[test]
    fn gpu_presets() {
        for slow in [true, false] {
            let a = options("av1_nvenc", slow, false);
            assert!(a.contains(&if slow { "p7" } else { "p1" }));
            assert!(a.contains(&"32"));
        }
        assert_eq!(pix("libx265", true), "yuv420p10le");
    }
    #[test]
    #[ignore = "requires ffmpeg and ffprobe on PATH"]
    fn media_round_trip() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("فیلم");
        fs::create_dir(&root).unwrap();
        let tools = Tools::find().unwrap();
        let ff = |args: &[&str], p: &Path| {
            let s = cmd(&tools.ffmpeg)
                .args(["-v", "error", "-y"])
                .args(args)
                .arg(p)
                .output()
                .unwrap();
            assert!(s.status.success(), "{}", String::from_utf8_lossy(&s.stderr));
        };
        let input = root.join("my.clip.mkv");
        ff(
            &[
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=320x192:r=24:d=1",
                "-f",
                "lavfi",
                "-i",
                "sine=d=1",
                "-c:v",
                "ffv1",
                "-c:a",
                "pcm_s16le",
            ],
            &input,
        );
        let before = fs::read(&input).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let mut batch = Batch::discover(tools.clone(), false, false, &stop).unwrap();
        let group = Dest::Sibling(Arc::new(Group::new(root.clone())));
        let saved = batch.encode(&input, &group, &stop, |_| {}).unwrap();
        assert_eq!(saved["stage"], "Compressed");
        let p = Path::new(saved["output"].as_str().unwrap());
        assert_eq!(p.file_name().unwrap(), "my.clip.mkv");
        assert_eq!(Probe::read(&tools, p, &stop).unwrap().count("audio"), 1);
        assert_eq!(fs::read(&input).unwrap(), before);
        let compact = root.join("tiny.ivf");
        ff(
            &[
                "-f",
                "lavfi",
                "-i",
                "color=s=320x192:r=25:d=0.2",
                "-c:v",
                "libaom-av1",
                "-crf",
                "45",
                "-cpu-used",
                "8",
                "-f",
                "ivf",
            ],
            &compact,
        );
        let copied = batch.encode(&compact, &group, &stop, |_| {}).unwrap();
        assert_eq!(copied["stage"], "Original copied");
        assert_eq!(
            fs::read(copied["output"].as_str().unwrap()).unwrap(),
            fs::read(&compact).unwrap()
        );
        let saved = batch.encode(&input, &Dest::Replace, &stop, |_| {}).unwrap();
        assert_eq!(saved["stage"], "Compressed");
        assert!(fs::metadata(&input).unwrap().len() < before.len() as u64);
        let avi = root.join("other.avi");
        ff(
            &[
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=240x160:d=1",
                "-c:v",
                "ffv1",
            ],
            &avi,
        );
        let mut slow = Batch::discover(tools.clone(), true, true, &stop).unwrap();
        let replaced = slow.encode(&avi, &Dest::Replace, &stop, |_| {}).unwrap();
        assert_eq!(replaced["stage"], "Compressed");
        assert!(avi.with_extension("mkv").is_file());
        assert!(!avi.exists());
        let input = root.join("tenbit.mkv");
        ff(
            &[
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=320x192:d=1",
                "-pix_fmt",
                "yuv420p10le",
                "-c:v",
                "ffv1",
            ],
            &input,
        );
        let saved = slow
            .encode(
                &input,
                &Dest::Files(Some(t.path().to_owned())),
                &stop,
                |_| {},
            )
            .unwrap();
        let output =
            Probe::read(&tools, Path::new(saved["output"].as_str().unwrap()), &stop).unwrap();
        assert!(output.videos().all(deep));
        let bad = root.join("broken.mp4");
        fs::write(&bad, b"broken").unwrap();
        assert!(batch.encode(&bad, &Dest::Replace, &stop, |_| {}).is_err());
        assert_eq!(fs::read(&bad).unwrap(), b"broken");
        let cancel = root.join("cancel.mkv");
        fs::write(&cancel, &before).unwrap();
        assert!(batch
            .encode(&cancel, &Dest::Replace, &stop, |v| {
                if v["stage"] == "Encoding" {
                    stop.store(true, Ordering::Release)
                }
            })
            .is_err());
        assert_eq!(fs::read(&cancel).unwrap(), before);
        assert!(fs::read_dir(root).unwrap().all(|r| !r
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".framefold-")));
    }
}
