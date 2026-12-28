// A small button on the video under the pointer. It only opens the popup: what can be loaded is decided there.

(() => {
  const api = globalThis.browser ?? globalThis.chrome;
  const SMALLEST = { width: 240, height: 130 };
  let isOn = true;
  let host = null;
  let last = 0;

  api.storage.local.get({ button: true }).then((stored) => (isOn = stored.button));
  api.storage.onChanged.addListener((changes) => {
    if (changes.button) isOn = changes.button.newValue;
    if (!isOn) hide();
  });

  function make() {
    host = document.createElement("div");
    host.style.cssText = "all: initial; position: fixed; z-index: 2147483647; display: none;";
    // Closed, so that the styles and scripts of the page leave it alone.
    const root = host.attachShadow({ mode: "closed" });
    const button = document.createElement("button");
    button.textContent = `\u2193 ${api.i18n.getMessage("load")}`;
    button.title = api.i18n.getMessage("menu");
    button.style.cssText =
      "all: initial; cursor: pointer; padding: 6px 10px; border-radius: 6px; background: #121212e6;" +
      "color: #f2f2f2; font: 13px system-ui; border: 1px solid #ffffff33;";
    button.addEventListener("click", (event) => {
      event.preventDefault();
      event.stopPropagation();
      // A page can click too, but only a person makes a trusted click.
      if (event.isTrusted) api.runtime.sendMessage({ kind: "open" }).catch(() => {});
    });
    root.append(button);
    document.documentElement.append(host);
  }

  function hide() {
    if (host) host.style.display = "none";
  }

  // The controls of most players lie over the video, so the place counts and not what is under the pointer.
  document.addEventListener(
    "pointermove",
    ({ clientX: x, clientY: y }) => {
      if (!isOn || Date.now() - last < 150) return;
      last = Date.now();
      for (const video of document.querySelectorAll("video")) {
        const box = video.getBoundingClientRect();
        const isLarge = box.width >= SMALLEST.width && box.height >= SMALLEST.height;
        if (!isLarge || x < box.left || x > box.right || y < box.top || y > box.bottom) continue;
        if (!host) make();
        host.style.display = "block";
        host.style.top = `${Math.max(box.top, 0) + 10}px`;
        host.style.right = `${Math.max(document.documentElement.clientWidth - box.right, 0) + 10}px`;
        return;
      }
      hide();
    },
    { passive: true, capture: true },
  );
  document.addEventListener("scroll", hide, { passive: true, capture: true });
})();
