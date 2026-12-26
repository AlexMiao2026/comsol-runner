import { Channel, invoke } from "@tauri-apps/api/core";
import type { Intent, RamBar, View } from "./contract";

// Clone just the changed branches so memoized components retain the other references.
// A one-element array replaces a whole container, including when an array changes length.
function applyChanges(previous: unknown, changes: unknown): unknown {
  if (changes === null || typeof changes !== "object") return changes;
  if (Array.isArray(changes)) {
    if (changes.length === 1) return changes[0];
    const bar = previous as RamBar;
    const [label, suffix] = changes;
    return { ...bar, reading: { ...bar.reading, label, about: label + suffix } };
  }
  const next = (Array.isArray(previous) ? previous.slice() : { ...previous as object }) as Record<string, unknown>;
  for (const [key, change] of Object.entries(changes)) {
    if (!Object.hasOwn(next, key)) throw new Error("Invalid view update");
    next[key] = applyChanges(next[key], change);
  }
  return next;
}

/** From now on every new view is shown with this. The present one comes at once. */
export function attach(show: (view: View) => void) {
  const screen = new Channel<View | { changes: unknown } | { title: string; clock: string; free: string; sidebar: View["sidebar"] }>();
  let current: View | undefined;
  // WebView2 may continue delivering updates while hidden. Keep only the newest frame.
  let latest: View | undefined;
  let frame: number | undefined;
  function draw() {
    frame = undefined;
    if (latest && !document.hidden) {
      show(latest);
      latest = undefined;
    }
  }
  function schedule() {
    if (!document.hidden && latest && frame === undefined) frame = requestAnimationFrame(draw);
  }
  screen.onmessage = (view) => {
    if ("changes" in view) {
      current = applyChanges(current, view.changes) as View;
    } else if ("free" in view) {
      if (!current?.page || !("files" in current.page)) return;
      const { title, clock, free, sidebar } = view;
      current = { ...current, title, clock, sidebar, page: { files: { ...current.page.files, free } } };
    } else {
      if (view.page && "queue" in view.page) {
        const queue = view.page.queue;
        if (queue.reuseLists && current?.page && "queue" in current.page) {
          const before = current.page.queue;
          queue.choices = before.choices;
          queue.rows = before.rows;
          queue.finished = before.finished;
        } else for (const { controls } of queue.rows) {
          if (controls.group !== null) controls.fields = queue.choices[controls.group]!;
        }
      }
      current = view;
    }
    // Sparse updates are already coalesced by the window. Do not wake the compositor twice.
    if ("changes" in view && frame === undefined && !document.hidden) {
      show(current);
      return;
    }
    latest = current;
    schedule();
  };
  function visibility() {
    if (document.hidden) latest = undefined;
    void invoke("visible", { show: !document.hidden });
  }
  document.addEventListener("visibilitychange", visibility);
  visibility();
  void invoke("attach", { screen });
  return () => {
    screen.onmessage = () => {};
    if (frame !== undefined) cancelAnimationFrame(frame);
    document.removeEventListener("visibilitychange", visibility);
  };
}

// Wait for delivery to the window, not for the engine. A drop must arrive after the final pointer move.
let delivered = Promise.resolve();
export function send(intent: Intent) {
  delivered = delivered.then(() => invoke<void>("send", { intent })).catch((error) => {
    console.error("Could not send the action to the window.", error);
  });
}
