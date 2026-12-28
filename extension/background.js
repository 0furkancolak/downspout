// Hands links and downloads to the app through the browser's own channel to programs on this computer.

const HOST = "app.downspout.host";
const api = globalThis.browser ?? globalThis.chrome;

async function cookiesFor(url, storeId) {
  try {
    const cookies = await api.cookies.getAll(storeId ? { url, storeId } : { url });
    return cookies.map(({ name, value }) => `${name}=${value}`).join("; ");
  } catch {
    return "";
  }
}

/** On from the start. Whoever installs a download manager wants it to download. */
async function catches() {
  return (await api.storage.local.get({ catches: true })).catches;
}

/**
 * Hides the browser's own bubble of downloads while the app takes them. Firefox cannot do it, and an older
 * Chromium cannot either.
 */
async function followSetting() {
  try {
    await api.downloads.setUiOptions?.({ enabled: !(await catches()) });
  } catch (error) {
    console.warn("Downspout:", error);
  }
}

api.runtime.onStartup.addListener(followSetting);
api.runtime.onInstalled.addListener(followSetting);
api.storage.onChanged.addListener(followSetting);

// No extension may replace the downloads page of a browser. But it may see that the page opens, and then the
// window of the app opens instead. The page stays when there is no app.
const DOWNLOADS_PAGE = /^(chrome|edge|brave|vivaldi):\/\/downloads\/?$|^about:downloads$/;

api.tabs.onUpdated.addListener(async (tabId, change, tab) => {
  const url = change.url ?? (change.status === "loading" ? (tab.pendingUrl ?? tab.url) : undefined);
  if (!DOWNLOADS_PAGE.test(url ?? "") || tab.incognito || !(await catches())) return;
  try {
    const answer = await api.runtime.sendNativeMessage(HOST, { kind: "show" });
    if (!answer?.ok) throw new Error(answer?.error ?? "Downspout did not answer");
  } catch (error) {
    return showProblem(error);
  }
  clearProblem();
  try {
    const { length } = await api.tabs.query({ windowId: tab.windowId });
    // Without its last tab the window of the browser would close.
    await (length > 1 ? api.tabs.remove(tabId) : api.tabs.update(tabId, { url: "about:blank" }));
  } catch {
    // The person was faster and closed it.
  }
});

/** Resolves when the app has the address, and rejects when there is no app. */
async function send(url, { page, name } = {}) {
  const answer = await api.runtime.sendNativeMessage(HOST, {
    kind: "add",
    url,
    page: /^https?:/.test(page ?? "") ? page : null,
    name: name || null,
    cookie: await cookiesFor(url),
    userAgent: navigator.userAgent,
  });
  if (!answer?.ok) throw new Error(answer?.error ?? "Downspout did not answer");
}

function showProblem(error) {
  console.warn("Downspout:", error);
  api.action.setBadgeText({ text: "!" });
  api.action.setTitle({ title: `Downspout: ${error?.message ?? error}` });
}

function clearProblem() {
  api.action.setBadgeText({ text: "" });
  api.action.setTitle({ title: "Downspout" });
}

api.runtime.onInstalled.addListener(() => {
  api.contextMenus.removeAll(() => {
    api.contextMenus.create({
      id: "download",
      title: api.i18n.getMessage("menu"),
      contexts: ["link", "image", "video", "audio"],
      targetUrlPatterns: ["http://*/*", "https://*/*"],
    });
  });
});

api.contextMenus.onClicked.addListener((info) => {
  const url = info.linkUrl ?? info.srcUrl;
  if (url) send(url, { page: info.pageUrl }).then(clearProblem, showProblem);
});

// The browser begins as always. Only when the app has taken the address does the browser let go of it, so a
// download is never lost.
api.downloads.onCreated.addListener(async (item) => {
  const url = item.finalUrl || item.url;
  // A private window leaves no trace, and the list of the app would be one.
  if (!(await catches()) || item.incognito || !/^https?:/.test(url)) return;
  // The browser lists old downloads again when it starts.
  if (item.state !== "in_progress" || Date.now() - Date.parse(item.startTime) > 60_000) return;
  try {
    await send(url, { page: item.referrer });
    clearProblem();
  } catch (error) {
    return showProblem(error);
  }
  try {
    await api.downloads.cancel(item.id);
    await api.downloads.erase({ id: item.id });
  } catch {
    // It was done already. Then there are two files, which is better than none.
  }
});
