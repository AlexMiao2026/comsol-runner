/* A row edits its waiting group. A timeline clip addresses only the run it represents. */
(function () {
  "use strict";

  const { $, el, button, makeFields, updateFields, placeNear } = panel;
  const queue = panel.page("queue");
  const menu = $("job-menu");
  const page = $("page-queue");
  let back;

  function item(label, run) {
    const node = button(label, "", run);
    node.setAttribute("role", "menuitem");
    node.tabIndex = -1;
    return node;
  }

  const editable = (jobs, key) => jobs.length > 0 && (key !== "gpu" || jobs.some((job) => job.canUseGpu));
  queue.editable = editable;

  function show(target, event) {
    const id = target.dataset.id;
    const entry = panel.entries.find((e) => e.id === id || e.jobs.some((job) => job.id === id));
    if (!entry) return;
    const waiting = entry.waiting.filter((job) => entry.id === id || job.id === id);
    const box = target.getBoundingClientRect();
    const place = () => placeNear(menu, event?.clientX ?? box.left, event?.clientY ?? box.bottom);
    const fields = makeFields((settings) => {
      menu.hidePopover();
      panel.send({ action: "set", jobs: waiting.map((job) => job.id), ...settings });
    });
    if (waiting.length) updateFields(fields, waiting);

    function options(key, select) {
      back = () => main(key);
      const previous = item("‹  " + select.getAttribute("aria-label"), back);
      const choices = [...select.options].filter((opt) => opt.value !== "mixed").map((opt) => {
        const choice = item(opt.text, () => {
          if (opt.selected) return menu.hidePopover();
          select.value = opt.value;
          select.dispatchEvent(new Event("change"));
        });
        if (key === "priority") choice.prepend(panel.priorityMark(opt.value));
        choice.setAttribute("role", "menuitemradio");
        choice.setAttribute("aria-checked", String(opt.selected));
        return choice;
      });
      menu.replaceChildren(previous, ...choices);
      if (select.title) menu.append(el("small", null, select.title));
      place();
      (menu.querySelector('[aria-checked="true"]') || choices[0]).focus();
    }

    function main(focus) {
      back = null;
      const label = entry.label || id;
      const open = item("Open in Jobs", () => {
        menu.hidePopover();
        queue.inspect(id);
      });
      open.append(el("span", { "aria-hidden": "true" }, "↗"));
      menu.replaceChildren(el("b", null, label), open);
      let picked = open;
      for (const [key, { node }] of Object.entries(fields)) {
        if (!editable(waiting, key)) continue;
        const field = item(node.getAttribute("aria-label"), () => options(key, node));
        field.setAttribute("aria-haspopup", "menu");
        field.append(el("span", null, node.selectedOptions[0]?.text), el("i", { "aria-hidden": "true" }, "›"));
        menu.append(field);
        if (focus === key) picked = field;
      }
      menu.showPopover();
      place();
      picked.focus();
    }
    main();
  }

  menu.addEventListener("keydown", (event) => {
    const step = { ArrowUp: -1, ArrowDown: 1 }[event.key];
    if (event.key === "Tab") menu.hidePopover();
    else if (step) {
      const items = [...menu.querySelectorAll("button")];
      items[(items.indexOf(event.target) + step + items.length) % items.length].focus();
    } else if (event.key === "ArrowRight" && event.target.hasAttribute("aria-haspopup")) event.target.click();
    else if (event.key === "ArrowLeft" && back) back();
    else return;
    event.preventDefault();
  });

  function openMenu(event) {
    const target = event.target.closest(".row, .clip");
    if (!target) return;
    event.preventDefault();
    show(target, event.type === "contextmenu" ? event : null);
  }
  page.addEventListener("contextmenu", openMenu);
  page.addEventListener("keydown", (event) => {
    if (event.key === "ContextMenu" || (event.shiftKey && event.key === "F10")) openMenu(event);
  });
})();
