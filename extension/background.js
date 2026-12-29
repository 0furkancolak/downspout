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

/** The window of the app waits for this while a person connects the browser. */
api.runtime.onInstalled.addListener(() => {
  api.runtime.sendNativeMessage(HOST, { kind: "hello" }).then(clearProblem, showProblem);
});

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
async function send(url, { page, name, video } = {}) {
  const answer = await api.runtime.sendNativeMessage(HOST, {
    kind: "add",
    url,
    page: /^https?:/.test(page ?? "") ? page : null,
    name: name || null,
    video: video ?? null,
    cookie: await cookiesFor(url),
    userAgent: navigator.userAgent,
  });
  if (!answer?.ok) throw new Error(answer?.error ?? "Downspout did not answer");
}

/** Which qualities there are behind an address. */
async function offer({ url, page }) {
  const answer = await api.runtime.sendNativeMessage(HOST, {
    kind: "offer",
    url,
    page: /^https?:/.test(page ?? "") ? page : null,
    cookie: await cookiesFor(url),
    userAgent: navigator.userAgent,
  });
  if (!answer?.ok) throw new Error(answer?.error ?? "Downspout did not answer");
  return { offer: answer.offer };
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

// What the pages play. Kept in memory for each tab until it goes to another page.

const MOST_FOUND = 40;
/** Clicks and other small sounds of a page. */
const SMALLEST = 100_000;
const session = api.storage.session;
const keyOf = (tabId) => `found-${tabId}`;

/** One after the other, so that two answers at the same time do not write over each other. */
let turn = Promise.resolve();
function inTurn(work) {
  turn = turn.then(work).catch((error) => console.warn("Downspout:", error));
  return turn;
}

function classify(url, type) {
  // Its player gets the pieces in a way of its own, and alone they are of no use.
  if (url.hostname.endsWith(".googlevideo.com")) return null;
  const path = url.pathname.toLowerCase();
  if (/mpegurl|dash\+xml/.test(type) || /\.(m3u8|mpd)$/.test(path)) return "stream";
  if (/mp2t|iso\.segment/.test(type) || /\.(ts|m4s|cmf[av])$/.test(path)) return null;
  if (type.startsWith("video/")) return "video";
  if (type.startsWith("audio/")) return "audio";
  return null;
}

api.webRequest.onResponseStarted.addListener(
  (details) => {
    if (details.tabId < 0 || details.statusCode >= 400) return;
    const header = (name) =>
      details.responseHeaders?.find((header) => header.name.toLowerCase() === name)?.value ?? "";
    const kind = classify(new URL(details.url), header("content-type").toLowerCase());
    if (!kind) return;
    const size = Number(/\/(\d+)$/.exec(header("content-range"))?.[1] ?? header("content-length")) || null;
    if (kind !== "stream" && size !== null && size < SMALLEST) return;
    inTurn(async () => {
      const key = keyOf(details.tabId);
      const found = (await session.get({ [key]: [] }))[key];
      if (found.length >= MOST_FOUND || found.some((one) => one.url === details.url)) return;
      found.push({ url: details.url, kind, size });
      await session.set({ [key]: found });
      await api.action.setBadgeText({ tabId: details.tabId, text: String(found.length) });
    });
  },
  { urls: ["http://*/*", "https://*/*"], types: ["media", "xmlhttprequest", "object", "other"] },
  ["responseHeaders"],
);

function forget(tabId) {
  inTurn(async () => {
    await session.remove(keyOf(tabId));
    await api.action.setBadgeText({ tabId, text: "" }).catch(() => {});
  });
}

api.tabs.onRemoved.addListener(forget);
// Only the part after "#" changes when somebody jumps within a page.
const addresses = new Map();
api.tabs.onUpdated.addListener((tabId, change) => {
  if (!change.url) return;
  const address = change.url.split("#")[0];
  if (addresses.get(tabId) !== address) forget(tabId);
  addresses.set(tabId, address);
});
api.tabs.onRemoved.addListener((tabId) => addresses.delete(tabId));

async function openPopup(tab) {
  try {
    await api.action.openPopup({ windowId: tab.windowId });
  } catch {
    // Older browsers only open it for a click on the button itself.
    const url = api.runtime.getURL(`popup.html?tab=${tab.id}`);
    await api.windows.create({ url, type: "popup", width: 420, height: 600 });
  }
}

api.runtime.onMessage.addListener((message, sender, answer) => {
  if (message.kind === "open" && sender.tab) {
    openPopup(sender.tab);
    return false;
  }
  // The button on a video lives in the page, and a page may only ask for the popup.
  const works = { send: () => send(message.url, message), offer: () => offer(message) };
  if (!Object.hasOwn(works, message.kind) || !sender.url?.startsWith(api.runtime.getURL(""))) return false;
  works[message.kind]().then(
    (result) => answer({ ok: true, ...result }),
    (error) => answer({ ok: false, error: String(error?.message ?? error) }),
  );
  return true;
});
