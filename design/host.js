"use strict";

const get = id => document.getElementById(id);
const preview = get("preview"), stage = get("stage"), page = get("page");
const preset = get("preset"), width = get("width"), height = get("height"), theme = get("theme");

function review(target) {
  preview.contentWindow.postMessage({ type: "review", theme: theme.value, target }, "*");
}

function resize() {
  if (preset.value === "fit") {
    width.value = Math.max(1, stage.clientWidth - 24);
    height.value = Math.max(1, stage.clientHeight - 24);
  }
  preview.width = width.value;
  preview.height = height.value;
  review();
}

addEventListener("message", event => {
  if (event.source !== preview.contentWindow) return;
  const { type, pages, current, issues, look, w, h } = event.data;
  if (type === "ready") {
    page.replaceChildren(...pages.map(([id, name]) => new Option(name, id)));
    page.disabled = false;
    review();
    return;
  }
  if (type !== "report" || look !== theme.value || w !== +preview.width || h !== +preview.height) return;
  page.value = current;
  document.querySelector("a").href = "app.html#page=" + current;
  const result = issues.length ? issues.length + " to review" : "No layout findings";
  get("status").textContent = `${page.selectedOptions[0].text} · ${w} × ${h} px · ${result}`;
  get("findings").replaceChildren(...issues.map(issue => {
    const item = document.createElement("li");
    item.textContent = issue;
    return item;
  }));
});

preset.onchange = () => {
  if (preset.value.includes("x")) [width.value, height.value] = preset.value.split("x");
  resize();
};
for (const input of [width, height]) input.onchange = () => {
  input.value = Math.max(+input.min, Math.min(+input.max, Math.round(+input.value)));
  preset.value = "custom";
  resize();
};
page.onchange = () => review(page.value);
theme.onchange = () => review();
get("check").onclick = () => {
  get("audit").open = true;
  review();
};
new ResizeObserver(resize).observe(stage);
resize();
