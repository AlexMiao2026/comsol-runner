import type { RunRect } from "./CompactRuns";

type Paint = { tint: string; edge: string; normal: string; running: string; selected: string; text: string; warn: string };
const palette = new Map<number, Paint>();

// Resolve the design tokens in the same sRGB space as the native clip buttons.
function colors(canvas: HTMLCanvasElement, hue: number) {
  const cached = palette.get(hue);
  if (cached) return cached;
  const sample = document.createElement("i");
  sample.className = "clip hue-" + hue;
  canvas.parentElement!.append(sample);
  const css = getComputedStyle(sample);
  const tint = `color-mix(in srgb, ${css.getPropertyValue("--hue")} 57%, white)`;
  const fill = (percent: number) => `color-mix(in srgb, ${tint} ${percent}%, ${css.getPropertyValue("--panel")})`;
  const paint = { tint, edge: `color-mix(in srgb, ${tint} 38%, transparent)`,
    normal: fill(10), running: fill(18), selected: fill(19),
    text: css.getPropertyValue("--text"), warn: css.getPropertyValue("--warn") };
  sample.remove();
  palette.set(hue, paint);
  return paint;
}

// Reuse common shapes at device resolution. Large or unusual rectangles draw directly.
// The cache holds at most 4 MiB of pixels, even while resizing or crossing displays.
const tiles = new Map<string, HTMLCanvasElement>();

function drawBox(ctx: CanvasRenderingContext2D, x: number, y: number, w: number, h: number,
  scale: number, color: Paint, fill: string, outline: string) {
  const path = new Path2D();
  path.roundRect(x, y, w, h, 3 * scale);
  ctx.fillStyle = fill;
  ctx.fill(path);
  ctx.save();
  ctx.clip(path);
  ctx.strokeStyle = color.edge;
  ctx.lineWidth = 2 * scale;
  ctx.stroke(path);
  // An inset shadow leaves a rounded cut-out shifted two pixels to the right.
  const edge = new Path2D();
  edge.rect(x, y, w, h);
  edge.roundRect(x + 2 * scale, y, w, h, 3 * scale);
  ctx.fillStyle = color.tint;
  ctx.fill(edge, "evenodd");
  if (outline) {
    ctx.strokeStyle = outline;
    ctx.stroke(path);
  }
  ctx.restore();
}

export function drawRuns(canvas: HTMLCanvasElement, boxes: RunRect[], width: number) {
  const scale = window.devicePixelRatio;
  const height = Math.ceil(boxes.reduce((bottom, b) => Math.max(bottom, b.top + b.height), 0));
  const w = Math.ceil(width * scale), h = Math.ceil(height * scale);
  if (canvas.width !== w || canvas.height !== h) {
    canvas.width = w;
    canvas.height = h;
  }
  canvas.style.width = w / scale + "px";
  canvas.style.height = h / scale + "px";
  const ctx = canvas.getContext("2d")!;
  ctx.clearRect(0, 0, w, h);
  const lit = canvas.querySelectorAll("[data-lit], :focus-visible");
  const selected = new Set(Array.from(lit, button => button.getAttribute("data-run")));
  const raised: RunRect[] = [];
  function paint(box: RunRect, active: boolean) {
    const { clip, left, top, width, height } = box;
    const color = colors(canvas, clip.hue);
    const x = Math.round(left * scale), y = Math.round(top * scale);
    const w = Math.round((left + width) * scale) - x, h = Math.round((top + height) * scale) - y;
    if (w <= 0 || h <= 0) return;
    const fill = active ? color.selected : clip.look === "running" ? color.running : color.normal;
    const outline = active ? color.text : clip.warned ? color.warn : "";
    if (w * h > 8192) return drawBox(ctx, x, y, w, h, scale, color, fill, outline);
    const key = [scale, w, h, clip.hue, active, clip.look, clip.warned].join("/");
    let tile = tiles.get(key);
    if (!tile) {
      tile = document.createElement("canvas");
      tile.width = w;
      tile.height = h;
      drawBox(tile.getContext("2d")!, 0, 0, w, h, scale, color, fill, outline);
      if (tiles.size >= 128) tiles.delete(tiles.keys().next().value!);
      tiles.set(key, tile);
    }
    ctx.drawImage(tile, x, y);
  }
  for (const box of boxes) {
    if (box.clip.picked || selected.has(box.clip.job)) raised.push(box);
    else paint(box, false);
  }
  for (const box of raised) paint(box, true);
}
