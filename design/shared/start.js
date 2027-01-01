// Install the pages once, in sidebar order. Switching pages keeps their selections and filters.
(async function () {
  "use strict";

  const pages = {
    queue: ["queue", "menu", "drag", "timeline", "resize", "memory", "schedule", "list"],
    jobs: ["jobs", "detail"],
    projects: ["projects"],
    files: ["files"],
    settings: ["settings"],
  };

  function layout(id) {
    return new Promise((resolve, reject) => {
      const frame = document.createElement("iframe");
      frame.hidden = true;
      frame.src = `${id}/${id}.html?layout`;
      function receive(event) {
        if (event.source !== frame.contentWindow || event.data?.type !== "layout") return;
        finish();
        resolve(event.data.markup);
      }
      function finish() {
        clearTimeout(timeout);
        removeEventListener("message", receive);
        frame.remove();
      }
      const timeout = setTimeout(() => {
        finish();
        reject(new Error("Cannot load " + frame.src));
      }, 5000);
      addEventListener("message", receive);
      document.body.append(frame);
    });
  }

  function controller(src) {
    return new Promise((resolve, reject) => {
      const script = document.createElement("script");
      script.async = false;
      script.src = src;
      script.onload = resolve;
      script.onerror = () => reject(new Error("Cannot load " + src));
      document.head.append(script);
    });
  }

  try {
    const ids = Object.keys(pages);
    const layouts = await Promise.all(ids.map(layout));
    ids.forEach((id, index) => panel.addPage(id, layouts[index]));
    await Promise.all(ids.flatMap(id => pages[id].map(file => controller(`${id}/${file}.js`))));
    document.body.inert = false;
    panel.start("queue");
    window.dispatchEvent(new Event("pagechange"));
  } catch (error) {
    document.body.inert = false;
    document.body.textContent = error.message;
    throw error;
  }
})();
