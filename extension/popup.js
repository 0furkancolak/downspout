const api = globalThis.browser ?? globalThis.chrome;
const catches = document.getElementById("catches");
const state = document.getElementById("state");

api.storage.local.get("catches").then((stored) => (catches.checked = stored.catches ?? false));
catches.addEventListener("change", () => api.storage.local.set({ catches: catches.checked }));

api.runtime.sendNativeMessage("app.downspout.host", { kind: "hello" }).then(
  (answer) => (state.textContent = `Connected to Downspout ${answer.version}. A right click on a link works too.`),
  () => (state.textContent = "The app was not found. Open Downspout, and choose Settings, Browsers, Connect."),
);
