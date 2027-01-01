// Browsers block fetch between local files. Send only the inert layout to the frame that requested it.
(function () {
  "use strict";

  const template = document.querySelector("template");
  if (parent !== window && location.search === "?layout") {
    parent.postMessage({ type: "layout", markup: template.innerHTML }, "*");
    return;
  }

  // Opening a page directly uses the same navigation and sample engine as the full preview.
  const params = new URLSearchParams(location.hash.slice(1));
  params.set("page", template.content.querySelector("section").id.slice("page-".length));
  const app = document.createElement("iframe");
  app.title = document.title;
  app.style.cssText = "position:fixed; inset:0; width:100%; height:100%; border:0";
  app.src = "../app.html#" + params;
  document.body.append(app);
})();
