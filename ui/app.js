"use strict";
const $ = (id) => document.getElementById(id);
const icons = {
  home: "M3 3h7v7H3z M14 3h7v7h-7z M3 14h7v7H3z M14 14h7v7h-7z",
  queue: "M8 6h13M8 12h13M8 18h13M3 6h.1M3 12h.1M3 18h.1",
  folder: "M2 8V5q0-2 2-2h5l3 3h7q2 0 2 2v2M3 9h17q2 0 1 2l-2 9H2Z",
  chip: "M6 6h12v12H6z M9 9h6v6H9z M9 2v4m6-4v4M9 18v4m6-4v4M2 9h4m-4 6h4m12-6h4m-4 6h4",
  history: "M3 11a9 9 0 1 1 2 7M2 4v6h6M12 7v5l3 2",
  about: "M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0M12 11v6M12 7h.01",
  file: "M5 2h9l5 5v14H5z M14 2v6h5M9 12h6m-6 4h6",
  bolt: "m14 2-10 12h7l-1 8 10-13h-7z",
  layers: "m12 3 9 5-9 5-9-5z M3 12l9 5 9-5 M3 16l9 5 9-5",
  play: "m7 4 13 8-13 8z",
  pause: "M7 5v14M17 5v14",
  stop: "M5 5h14v14H5z",
  arrow: "M4 12h15m-6-6 6 6-6 6",
  film: "M3 4h18v16H3z M7 4v16m10-16v16M3 9h4m-4 6h4m10-6h4m-4 6h4",
  close: "m6 6 12 12M18 6 6 18",
  check: "M3 12l6 6L21 6",
};
function icon(name) {
  return (
    '<svg class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.55" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="' +
    icons[name] +
    '"/></svg>'
  );
}
document
  .querySelectorAll("[data-icon]")
  .forEach((el) => (el.innerHTML = icon(el.dataset.icon)));
const pages = [
  [
    "dashboard",
    "Dashboard",
    "home",
    "Video & folder compressor",
    "Add media, choose a mode, and compress locally.",
  ],
  [
    "queue",
    "Queue",
    "queue",
    "Compression queue",
    "Track each video through encoding and verification.",
  ],
  [
    "groups",
    "Batch folders",
    "folder",
    "Batch folders",
    "Review the destination for each folder in this batch.",
  ],
  [
    "hardware",
    "GPU & settings",
    "chip",
    "Hardware & settings",
    "Manage encoder selection and individual file output.",
  ],
  [
    "history",
    "History",
    "history",
    "Compression history",
    "Recent results saved on this PC.",
  ],
  [
    "about",
    "About",
    "about",
    "About Framefold",
    "Local video compression for Windows.",
  ],
];
const esc = (s) =>
  String(s ?? "").replace(
    /[&<>"']/g,
    (c) =>
      ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[
        c
      ],
  );
function send(action, extra = {}) {
  window.ipc?.postMessage(JSON.stringify({ action, ...extra }));
}
function load(key, fallback) {
  try {
    return JSON.parse(localStorage.getItem(key)) ?? fallback;
  } catch {
    return fallback;
  }
}
function save(key, v) {
  try {
    localStorage.setItem(key, JSON.stringify(v));
  } catch {}
}
function size(n) {
  let x = Number(n) || 0,
    i = 0;
  const u = ["B", "KiB", "MiB", "GiB", "TiB"];
  while (x >= 1024 && i < 4) {
    x /= 1024;
    i++;
  }
  return (i ? x.toFixed(1) : x) + " " + u[i];
}
function pretty(e) {
  if (!e) return "Automatic selection";
  const [c, h] = e.split("_");
  return (
    { libx264: "CPU · H.264", libx265: "CPU · HEVC", libsvtav1: "CPU · AV1" }[
      e
    ] ||
    ({ nvenc: "NVIDIA", qsv: "Intel", amf: "AMD" }[h] || h) +
      " · " +
      c.toUpperCase()
  );
}
const state = {
  page: "dashboard",
  mode: load("preset", "fast"),
  cpu: load("cpu", false),
  rows: new Map(),
  history: load("history", []),
  pending: [],
  modal: null,
  busy: false,
  paused: false,
  cancelling: false,
  output: null,
  tools: null,
  gpus: [],
  ram: 0,
  encoder: "",
  samples: [],
};
if (!Array.isArray(state.history)) state.history = [];
document.querySelector("nav").innerHTML = pages
  .map(
    ([id, name, ico]) =>
      `<button class="nav" data-view="${id}" title="${name}" aria-label="${name}">${icon(ico)}<span>${name}</span></button>`,
  )
  .join("");
function toast(s) {
  $("toast").textContent = s;
  $("toast").classList.add("show");
  clearTimeout(toast.timer);
  toast.timer = setTimeout(() => $("toast").classList.remove("show"), 4000);
}
function button(a, s) {
  return '<button class="glass" data-act="' + a + '">' + s + "</button>";
}
function empty(ico, title, sub) {
  return (
    '<div class="empty"><i class="glyph">' +
    icon(ico) +
    "</i><div><b>" +
    esc(title) +
    "</b><small>" +
    esc(sub) +
    "</small></div></div>"
  );
}
function row(r) {
  const active = r.stage !== "Queued" && !r.done;
  const details =
    r.done && r.after != null
      ? size(r.size) + " → " + size(r.after)
      : active && r.speed > 0
        ? [
            size(r.bytes),
            Math.round(r.fps) + " fps",
            r.speed.toFixed(1) + "×",
            r.eta != null ? Math.ceil(r.eta) + "s left" : "",
          ]
            .filter(Boolean)
            .join(" · ")
        : size(r.size) + " · " + r.dest;
  const progress = active
    ? '<div class="track" role="progressbar" aria-label="Encoding progress" aria-valuemin="0" aria-valuemax="100" aria-valuenow="' +
      Math.round(r.pct || 0) +
      '"><i style="width:' +
      Math.min(100, Math.max(0, r.pct || 0)) +
      '%"></i></div>'
    : "";
  const status =
    r.stage === "Encoding" && r.pct > 0 ? Math.floor(r.pct) + "%" : r.stage;
  return (
    '<div class="row"><i class="glyph">' +
    icon(r.done && !r.error ? "check" : "film") +
    '</i><div class="info"><b title="' +
    esc(r.path) +
    '">' +
    esc(r.name) +
    "</b><small>" +
    esc(details) +
    "</small>" +
    progress +
    '</div><button class="link ' +
    (r.error ? "error" : "") +
    '" data-details="' +
    r.id +
    '">' +
    esc(status) +
    "</button>" +
    (!state.busy
      ? '<button class="iconbtn" data-remove="' +
        r.id +
        '" aria-label="Remove from queue">' +
        icon("close") +
        "</button>"
      : "") +
    "</div>"
  );
}
// Keep the GPU scale fixed. A missing counter leaves a gap in the trace.
function plotGpu(value) {
  const valid = Number.isFinite(value) && value >= 0 && value <= 100;
  const samples = state.samples;
  samples.push(valid ? value : null);
  if (samples.length > 60) samples.shift();
  $("rate").textContent = valid ? Math.round(value) + "%" : "N/A";
  $("rate").title = valid ? "Windows GPU utilization" : "Windows GPU counters unavailable";
  const path = [];
  let connected = false;
  samples.forEach((point, index) => {
    if (point !== null) {
      const x = ((60 - samples.length + index) * 180 / 59).toFixed(1);
      const y = (47 - point * 0.44).toFixed(1);
      path.push((connected ? "L" : "M") + x + " " + y);
      if (!connected) path.push("h0.1");
    }
    connected = point !== null;
  });
  $("signal").setAttribute("d", path.join(" "));
}
function render() {
  const v = pages.find((p) => p[0] === state.page);
  $("heading").textContent = v[3];
  $("subtitle").textContent = v[4];
  document.querySelectorAll("nav button").forEach((b) => {
    const on = b.dataset.view === v[0];
    b.classList.toggle("active", on);
    b.setAttribute("aria-current", on ? "page" : "false");
  });
  const dash = state.page === "dashboard";
  $("dashboard").hidden = !dash;
  $("secondary").hidden = dash;
  const rows = [...state.rows.values()],
    queued = rows.filter((r) => r.stage === "Queued"),
    active = rows.find((r) => !r.done && r.stage !== "Queued");
  $("count").textContent = rows.length;
  document.querySelectorAll("[data-mode]").forEach((b) => {
    const on = b.dataset.mode === state.mode;
    b.disabled = state.busy;
    b.classList.toggle("active", on);
    b.setAttribute("aria-pressed", on);
  });
  $("start").disabled = state.busy || !queued.length;
  $("pause").disabled = $("cancel").disabled = !state.busy || state.cancelling;
  $("pause").querySelector("span").textContent = state.paused
    ? "Resume batch"
    : "Pause after file";
  $("pause").setAttribute("aria-label", $("pause").textContent.trim());
  $("pause").title = $("pause").textContent.trim();
  $("status").textContent = state.cancelling
    ? "Stopping…"
    : state.paused
      ? active
        ? "Pausing after file"
        : "Batch paused"
      : state.busy
        ? active?.stage || "Preparing batch"
        : queued.length
          ? queued.length + " queued"
          : "Ready";
  $("gpu").textContent =
    state.gpus.find((g) => /nvidia|radeon|arc/i.test(g)) ||
    state.gpus[0] ||
    "Local encoder";
  $("enc").textContent = state.encoder
    ? pretty(state.encoder)
    : state.cpu
      ? "CPU encoding"
      : "Automatic selection";
  const noRows = empty(
    "queue",
    "Your queue is empty",
    "Add a video or a folder to get started.",
  );
  if (dash) {
    const list = active ? [active, ...rows.filter((r) => r !== active)] : rows;
    $("dashRows").innerHTML = list.length
      ? list.slice(0, 3).map(row).join("")
      : noRows;
    return;
  }
  const sec = $("secondary");
  if (v[0] === "queue") {
    sec.innerHTML =
      '<div class="actions secondaryHead">' +
      button("files", "Browse files") +
      button("folder", "Browse folders") +
      (!state.busy && rows.some((r) => r.done)
        ? button("clear", "Clear finished")
        : "") +
      "</div>" +
      (rows.length ? rows.map(row).join("") : noRows);
  } else if (v[0] === "groups") {
    const groups = new Map();
    for (const r of rows) {
      if (r.group) {
        if (!groups.has(r.group)) groups.set(r.group, []);
        groups.get(r.group).push(r);
      }
    }
    sec.innerHTML =
      '<div class="actions secondaryHead">' +
      button("folder", "Browse folders") +
      "</div>" +
      (groups.size
        ? [...groups]
            .map(
              ([path, items]) =>
                '<div class="tile"><i class="glyph">' +
                icon("folder") +
                '</i><div class="info"><b class="ell" title="' +
                esc(path) +
                '">' +
                esc(path) +
                "</b><small>" +
                items.length +
                " videos · " +
                items.filter((r) => r.done).length +
                " finished · " +
                esc(items[0].dest) +
                "</small></div></div>",
            )
            .join("")
        : empty(
            "folder",
            "No folder jobs",
            "Browse or drop a folder to choose how its videos are saved.",
          ));
  } else if (v[0] === "hardware") {
    sec.innerHTML =
      '<div class="panel card"><h3>Hardware</h3><p>' +
      esc(state.gpus.join(" · ") || "Adapter name unavailable") +
      (state.ram ? " · " + Math.round(state.ram / 2 ** 30) + " GiB RAM" : "") +
      "</p><p>" +
      esc(
        state.encoder
          ? "Last selected encoder: " + pretty(state.encoder)
          : "Each batch tests compatible encoders on this PC.",
      ) +
      '</p><label><input id="cpu" type="checkbox" ' +
      (state.cpu ? "checked " : "") +
      (state.busy ? "disabled" : "") +
      '> Use CPU encoding only</label></div><div class="panel card"><h3>FFmpeg</h3><p>' +
      esc(state.tools?.detail || "Checking installation…") +
      "</p>" +
      button("refresh", "Check again") +
      '</div><div class="panel card"><h3>Individual file output</h3><p>' +
      esc(state.output || "Beside each original video") +
      '</p><div class="actions">' +
      (!state.busy
        ? button("output", "Choose folder") +
          (state.output ? button("reset", "Reset") : "")
        : "") +
      "</div></div>";
  } else if (v[0] === "history") {
    sec.innerHTML = state.history.length
      ? '<div class="actions secondaryHead">' +
        button("clearHistory", "Clear history") +
        "</div>" +
        state.history
          .slice(0, 100)
          .map(
            (r) =>
              '<div class="tile"><i class="glyph">' +
              icon("history") +
              '</i><div class="info"><b class="ell">' +
              esc(r.name) +
              "</b><small>" +
              esc(new Date(r.date).toLocaleString()) +
              " · " +
              esc(r.stage) +
              (r.after != null
                ? " · " + size(r.size) + " → " + size(r.after)
                : "") +
              '</small><small class="ell">' +
              esc(r.output || r.path) +
              "</small></div></div>",
          )
          .join("")
      : empty(
          "history",
          "No completed jobs yet",
          "Results appear here after a compression attempt.",
        );
  } else {
    sec.innerHTML =
      '<div class="panel card"><h3>Framefold 1</h3><p>Local video and folder compression for Windows. Framefold checks NVIDIA, Intel and AMD encoders, then uses a software encoder if needed.</p><p>Fast favors speed. Max compression uses a slower preset. Savings depend on the source video.</p><p>Interface typefaces: Poppins and Lora. Third-party notices are included in the source archive.</p></div>';
  }
}
function show(kind, html) {
  state.modal = kind;
  $("modal").innerHTML = html;
  if (!$("dialog").open) $("dialog").showModal();
}
function close() {
  if ($("dialog").open) $("dialog").close();
  state.modal = null;
  queueMicrotask(folderPrompt);
}
function folderPrompt() {
  if (state.modal || !state.pending.length) return;
  const f = state.pending[0];
  show(
    "folder",
    "<h2>Add folder</h2><p>" +
      esc(f.name || f.root) +
      " · " +
      f.count +
      " videos" +
      (f.skip ? " · " + f.skip + " linked or unreadable entries skipped" : "") +
      '</p><label class="choice"><input name="route" value="copy" type="radio" ' +
      (f.canCopy ? "checked" : "disabled") +
      "><b>Create a new folder</b><small>" +
      esc(
        f.canCopy
          ? f.name + " compressed"
          : "A drive root has no sibling folder.",
      ) +
      '</small></label><label class="choice"><input name="route" value="replace" type="radio" ' +
      (!f.canCopy ? "checked" : "") +
      '><b>Replace originals in place</b><small>A verified smaller MKV permanently replaces each original video.</small></label><p>The new folder preserves subfolders and includes original copies of videos that are already compact.</p><div class="actions">' +
      button("accept", "Queue folder") +
      button("dismiss", "Cancel") +
      "</div>",
  );
}
function folderChoice(accept) {
  const f = state.pending.shift();
  send(accept ? "accept" : "dismiss", {
    id: f.id,
    replace:
      document.querySelector("input[name=route]:checked")?.value === "replace",
  });
  close();
}
function details(id) {
  const r = state.rows.get(id);
  if (!r) return;
  show(
    "details",
    "<h2>" +
      esc(r.name) +
      "</h2><p>" +
      esc(r.stage) +
      (r.encoder ? " · " + esc(pretty(r.encoder)) : "") +
      "</p><pre>" +
      esc(r.error || r.output || r.path) +
      '</pre><div class="actions">' +
      (r.error && !state.busy
        ? '<button class="glass" data-retry="' + r.id + '">Queue again</button>'
        : "") +
      button("close", "Close") +
      "</div>",
  );
}
function remove(id) {
  if (!state.busy) {
    send("remove", { id });
    state.rows.delete(id);
  }
}
function act(a) {
  switch (a) {
    case "accept":
      folderChoice(true);
      break;
    case "dismiss":
      folderChoice(false);
      break;
    case "close":
      close();
      break;
    case "clear":
      for (const [id, r] of state.rows) if (r.done) remove(id);
      render();
      break;
    case "clearHistory":
      state.history = [];
      save("history", []);
      render();
      break;
    case "reset":
      send("output", { reset: true });
      break;
    case "start": {
      const ids = [...state.rows.values()]
        .filter((r) => r.stage === "Queued")
        .map((r) => r.id);
      if (!ids.length || state.busy) return;
      Object.assign(state, {
        busy: true,
        paused: false,
        cancelling: false,
      });
      send("start", { ids, mode: state.mode, cpu: state.cpu });
      render();
      break;
    }
    case "pause":
      if (state.busy) {
        state.paused = !state.paused;
        send("pause", { on: state.paused });
        render();
      }
      break;
    case "cancel":
      if (state.busy) {
        state.cancelling = true;
        send("cancel");
        render();
      }
      break;
    default:
      send(a);
  }
}
document.addEventListener("click", (e) => {
  const b = e.target.closest("button");
  if (!b || b.disabled) return;
  const d = b.dataset;
  if (d.view) {
    state.page = d.view;
    $("content").scrollTop = 0;
    render();
  } else if (d.mode) {
    state.mode = d.mode;
    save("preset", d.mode);
    render();
  } else if (d.act) act(d.act);
  else if (d.details) details(+d.details);
  else if (d.remove) {
    remove(+d.remove);
    render();
  } else if (d.retry) {
    Object.assign(state.rows.get(+d.retry), {
      stage: "Queued",
      error: null,
      done: false,
      pct: 0,
    });
    close();
    render();
  }
});
document.addEventListener("change", (e) => {
  if (e.target.id === "cpu") {
    state.cpu = e.target.checked;
    save("cpu", state.cpu);
    render();
  }
});
document.addEventListener("pointermove", (e) => {
  const b = e.target.closest(".glass");
  if (!b || b.disabled) return;
  const r = b.getBoundingClientRect();
  b.style.setProperty("--mx", (100 * (e.clientX - r.left)) / r.width + "%");
  b.style.setProperty("--my", (100 * (e.clientY - r.top)) / r.height + "%");
});
document.addEventListener("keydown", (e) => {
  if (e.ctrlKey && e.key.toLowerCase() === "o" && !state.modal) {
    e.preventDefault();
    send(e.shiftKey ? "folder" : "files");
  }
});
$("dialog").addEventListener("cancel", (e) => {
  e.preventDefault();
  if (state.modal === "folder") folderChoice(false);
  else close();
});
window.receive = function (v) {
  switch (v.type) {
    case "gpuUsage":
      plotGpu(v.percent);
      return;
    case "drag":
      $("drop").classList.toggle("over", v.on);
      return;
    case "notice":
      toast(v.message);
      return;
    case "error":
      if (state.modal) toast(v.message);
      else
        show(
          "error",
          "<h2>Compression details</h2><pre>" +
            esc(v.message) +
            "</pre>" +
            button("close", "Close"),
        );
      return;
    case "folder":
      state.pending.push(v);
      folderPrompt();
      return;
    case "add":
      v.rows.forEach((r) =>
        state.rows.set(r.id, { ...r, stage: "Queued", done: false, pct: 0 }),
      );
      if (!v.rows.length)
        toast("These files are already queued or could not be read.");
      break;
    case "job":
    case "done": {
      const r = state.rows.get(v.id);
      if (!r) return;
      Object.assign(r, v.data);
      if (r.encoder) state.encoder = r.encoder;
      if (v.type === "done") {
        r.done = true;
        state.history.unshift({
          name: r.name,
          path: r.path,
          output: r.output,
          stage: r.stage,
          size: r.size,
          after: r.after,
          date: Date.now(),
        });
        state.history = state.history.slice(0, 100);
        save("history", state.history);
      }
      break;
    }
    case "end":
      Object.assign(state, {
        busy: false,
        paused: false,
        cancelling: false,
      });
      break;
    case "output":
      state.output = v.path;
      break;
    case "tools":
      state.tools = v;
      break;
    case "hardware":
      state.gpus = Array.isArray(v.data.gpu) ? v.data.gpu : [];
      state.ram = Number(v.data.ram) || 0;
      break;
    default:
      return;
  }
  render();
};
render();
send("ready");
