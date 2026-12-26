/* Saves one moment of the simulated engine as the example that the windows show with --example:
 *   node design/export-example.mjs [FILE] */
import { readFileSync, writeFileSync } from "node:fs";
import vm from "node:vm";

const here = (path) => new URL(path, import.meta.url);

/* A clock that stands still, so the same example comes out every time. */
const NOW = Date.UTC(2026, 11, 22, 21, 11);
class FixedDate extends Date {
  constructor(...args) { super(...(args.length ? args : [NOW])); }
  static now() { return NOW; }
}

const window = {};
vm.runInNewContext(readFileSync(here("shared/sample-engine.js"), "utf8"), {
  window, Date: FixedDate, URLSearchParams, location: { hash: "" }, performance: { now: () => 0 }, setInterval() {}, setTimeout,
  document: {},
});

let state;
window.sampleEngine.subscribe((now) => { state = now; });
state.nextUp = window.sampleEngine.nextUp();
const inside = {};
for (const { id } of state.folders) inside[id] = await window.sampleEngine.files(id);

/* What only the simulation needs. */
// The HTML preview models file times before the desktop file view has them.
for (const files of Object.values(inside)) {
  for (const file of files) {
    delete file.createdAt;
    delete file.modifiedAt;
  }
}
for (const machine of state.machines) {
  delete machine.speed;
  if (machine.gpu) delete machine.gpu.speed;
}

/* One line for each job, folder and computer. */
const lines = (list) => `[\n${list.map((item) => `  ${JSON.stringify(item)}`).join(",\n")}\n]`;
const fields = (object, indent) => Object.entries(object).map(([key, value]) => `${indent}${JSON.stringify(key)}: ${Array.isArray(value) ? lines(value) : JSON.stringify(value)}`).join(",\n");
const file = process.argv[2] ?? here("../backend/pages/example/afternoon.json");
writeFileSync(file, `{\n"state": {\n${fields(state, "")}\n},\n"inside": {\n${Object.entries(inside).map(([id, files]) => `${JSON.stringify(id)}: ${JSON.stringify(files)}`).join(",\n")}\n}\n}\n`);
console.log(`${state.jobs.length} jobs, ${state.folders.length} folders, ${state.nextUp.length} next up`);
