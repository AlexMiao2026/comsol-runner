// Select a page in the temporary WebView2 profile, then detach before sampling.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { once } from "node:events";

const pages = { Jobs: "#jobs .job-choice", Projects: "#page-projects .project-choice" };
const name = process.argv[2];
if (!Object.hasOwn(pages, name)) throw new Error("Unknown desktop page");
const timer = setTimeout(() => { throw new Error("Timed out opening " + name); }, 12000);
const profile = process.env.WEBVIEW2_USER_DATA_FOLDER;
const port = parseInt(readFileSync(join(profile, "EBWebView", "DevToolsActivePort"), "utf8"), 10);
const tabs = await (await fetch("http://127.0.0.1:" + port + "/json/list")).json();
const tab = tabs.find(t => t.type === "page" && new URL(t.url).hostname === "tauri.localhost");
if (!tab) throw new Error("No runner page in test profile");
const socket = new WebSocket(tab.webSocketDebuggerUrl);
await once(socket, "open");
try {
  const expression = `new Promise(resolve => {
    const ready = () => {
      if (!document.querySelector("${pages[name]}")) return;
      observer.disconnect();
      resolve(true);
    };
    const observer = new MutationObserver(ready);
    observer.observe(document.body, { subtree: true, childList: true });
    document.querySelector('nav button[aria-label="${name}"]').click();
    ready();
  })`;
  const response = once(socket, "message");
  socket.send(JSON.stringify({ id: 1, method: "Runtime.evaluate", params: { expression, awaitPromise: true } }));
  const [event] = await response;
  if (JSON.parse(event.data).result?.result?.value !== true) throw new Error("Could not open " + name);
} finally {
  socket.close();
  clearTimeout(timer);
}
