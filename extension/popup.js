const api = globalThis.browser ?? globalThis.chrome;
const catches = document.getElementById("catches");
const state = document.getElementById("state");

document.documentElement.lang = api.i18n.getUILanguage();
document.getElementById("send").textContent = api.i18n.getMessage("send");
state.textContent = api.i18n.getMessage("looking");

api.storage.local.get({ catches: true }).then((stored) => (catches.checked = stored.catches));
catches.addEventListener("change", () => api.storage.local.set({ catches: catches.checked }));

api.runtime.sendNativeMessage("app.downspout.host", { kind: "hello" }).then(
  (answer) => (state.textContent = api.i18n.getMessage("connected", answer.version)),
  () => (state.textContent = api.i18n.getMessage("missing")),
);
