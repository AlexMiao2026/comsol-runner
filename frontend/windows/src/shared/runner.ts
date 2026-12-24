import { Channel, invoke } from "@tauri-apps/api/core";
import type { Intent, View } from "./contract";

/** From now on every new view is shown with this. The present one comes at once. */
export function attach(show: (view: View) => void) {
  const screen = new Channel<View>();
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
    latest = view;
    schedule();
  };
  document.addEventListener("visibilitychange", schedule);
  void invoke("attach", { screen });
  return () => {
    screen.onmessage = () => {};
    if (frame !== undefined) cancelAnimationFrame(frame);
    document.removeEventListener("visibilitychange", schedule);
  };
}

// Wait for delivery to the window, not for the engine. A drop must arrive after the final pointer move.
let delivered = Promise.resolve();
export function send(intent: Intent) {
  delivered = delivered.then(() => invoke<void>("send", { intent })).catch((error) => {
    console.error("Could not send the action to the window.", error);
  });
}
