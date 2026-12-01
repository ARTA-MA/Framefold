/* A rounded lens samples the backdrop at a small inward offset near its rim.
   Chromium supports local SVG filters on backdrops. Other engines keep blur. */
(() => {
  if (
    !CSS.supports("backdrop-filter", "url(#lens)") ||
    matchMedia(
      "(forced-colors: active), (prefers-reduced-transparency: reduce)",
    ).matches
  )
    return;
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg");
  svg.setAttribute("aria-hidden", "true");
  svg.style.cssText =
    "position:absolute;width:0;height:0;pointer-events:none;overflow:hidden";
  const defs = document.createElementNS(ns, "defs");
  svg.append(defs);
  document.body.append(svg);
  const cache = new Map();
  function lens(w, h) {
    const key = w + "x" + h;
    if (cache.has(key)) return cache.get(key);
    const radius = h / 2,
      rim = Math.min(7, radius / 2);
    const canvas = document.createElement("canvas");
    canvas.width = w;
    canvas.height = h;
    const context = canvas.getContext("2d");
    const map = context.createImageData(w, h);
    for (let y = 0; y < h; ++y)
      for (let x = 0; x < w; ++x) {
        const dx = x + 0.5 - Math.min(w - radius, Math.max(radius, x + 0.5));
        const dy = y + 0.5 - radius,
          length = Math.hypot(dx, dy);
        const depth = radius - length;
        const t = Math.max(0, Math.min(1, depth / rim));
        const bend =
          depth >= 0 && depth <= rim ? Math.sin(Math.PI * t) ** 1.25 : 0;
        const i = 4 * (y * w + x);
        map.data[i] = 128 - (112 * bend * dx) / (length || 1);
        map.data[i + 1] = 128 - (112 * bend * dy) / (length || 1);
        map.data[i + 2] = 128;
        map.data[i + 3] = 255;
      }
    context.putImageData(map, 0, 0);
    const filter = document.createElementNS(ns, "filter");
    const id = "glass-" + key;
    for (const [k, v] of Object.entries({
      id,
      x: "0%",
      y: "0%",
      width: "100%",
      height: "100%",
      "color-interpolation-filters": "sRGB",
    }))
      filter.setAttribute(k, v);
    const image = document.createElementNS(ns, "feImage");
    image.setAttribute("href", canvas.toDataURL());
    image.setAttribute("width", "100%");
    image.setAttribute("height", "100%");
    image.setAttribute("preserveAspectRatio", "none");
    image.setAttribute("result", "normal");
    const displace = document.createElementNS(ns, "feDisplacementMap");
    for (const [k, v] of Object.entries({
      in: "SourceGraphic",
      in2: "normal",
      scale: "9",
      xChannelSelector: "R",
      yChannelSelector: "G",
    }))
      displace.setAttribute(k, v);
    filter.append(image, displace);
    defs.append(filter);
    cache.set(key, id);
    return id;
  }
  const resize = new ResizeObserver((entries) => {
    for (const { target: b } of entries) {
      const w = b.offsetWidth,
        h = b.offsetHeight;
      if (w < 16 || h < 12 || w > 640 || h > 96) continue;
      b.style.backdropFilter =
        "url(#" + lens(w, h) + ") blur(4px) saturate(1.24)";
    }
  });
  function visit(node, apply) {
    if (node.nodeType !== 1) return;
    if (node.matches(".glass")) apply(node);
    node.querySelectorAll(".glass").forEach(apply);
  }
  document.querySelectorAll(".glass").forEach((b) => resize.observe(b));
  new MutationObserver((records) => {
    for (const r of records) {
      r.removedNodes.forEach((n) => visit(n, (b) => resize.unobserve(b)));
      r.addedNodes.forEach((n) => visit(n, (b) => resize.observe(b)));
    }
  }).observe(document.body, { childList: true, subtree: true });
})();
