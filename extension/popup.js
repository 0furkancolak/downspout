const api = globalThis.browser ?? globalThis.chrome;
const HOST = "app.downspout.host";
/** Pages that give their videos only to their own player. */
const ONLY_THERE = /^https?:\/\/([^/]+\.)?(youtube\.com|youtu\.be)\//;
/** Names that say nothing about the video. */
const EMPTY_NAME = /^(master|index|playlist|manifest|main|video|stream|chunklist|prog_index|hls|dash)?[\d_.-]*$/i;
const $ = (id) => document.getElementById(id);
const say = (key, ...values) => api.i18n.getMessage(key, values.map(String));

document.documentElement.lang = api.i18n.getUILanguage();
$("send").textContent = say("send");
$("buttonLabel").textContent = say("buttonOnVideos");
$("mediaTitle").textContent = say("played");
$("linksTitle").textContent = say("files");
$("allLabel").textContent = say("all");
$("state").textContent = say("looking");

for (const [id, name] of [["catches", "catches"], ["button", "button"]]) {
  api.storage.local.get({ [name]: true }).then((stored) => ($(id).checked = stored[name]));
  $(id).addEventListener("change", () => api.storage.local.set({ [name]: $(id).checked }));
}

function bytes(count) {
  if (!count) return "";
  const units = ["B", "KB", "MB", "GB", "TB"];
  const step = Math.min(Math.floor(Math.log10(count) / 3), units.length - 1);
  const value = count / 1000 ** step;
  return `${value.toLocaleString(undefined, { maximumFractionDigits: value < 10 ? 1 : 0 })} ${units[step]}`;
}

function nameOf(url) {
  const { pathname, hostname } = new URL(url);
  const last = pathname.split("/").filter(Boolean).pop() ?? hostname;
  try {
    return decodeURIComponent(last);
  } catch {
    return last;
  }
}

/** Texts of pages only ever become text, never markup. */
function make(tag, text, more = {}) {
  return Object.assign(document.createElement(tag), { textContent: text, ...more });
}

/** Goes through the background, which has the cookies and lives on when the popup closes. */
async function send(button, download) {
  button.disabled = true;
  const answer = await api.runtime.sendMessage({ kind: "send", ...download });
  if (answer?.ok) button.textContent = `\u2713 ${say("added")}`;
  else {
    button.disabled = false;
    $("state").className = "problem";
    $("state").textContent = answer?.error ?? say("missing");
  }
  return Boolean(answer?.ok);
}

async function showQualities(url, tab) {
  const page = tab.url;
  $("video").hidden = false;
  $("qualities").replaceChildren();
  $("videoTitle").textContent = say("video");
  $("videoState").className = "";
  $("videoState").textContent = say("asking");
  const answer = await api.runtime.sendMessage({ kind: "offer", url, page });
  if (!answer?.ok) {
    $("videoState").className = "problem";
    $("videoState").textContent = answer?.error ?? say("missing");
    return;
  }
  const { heights, hasAudio } = answer.offer;
  const title = EMPTY_NAME.test(answer.offer.title) && tab.title ? tab.title : answer.offer.title;
  $("videoTitle").textContent = title;
  $("videoTitle").title = title;
  $("videoState").textContent = "";
  const choices = [[say("best"), "best"]];
  for (const { height, size } of heights) {
    choices.push([[`${height}p`, size && `\u2248 ${bytes(size)}`].filter(Boolean).join(" \u00b7 "), { height }]);
  }
  if (hasAudio) choices.push([say("sound"), "audio"]);
  for (const [label, video] of choices) {
    const button = make("button", label, { className: video === "best" ? "main" : "" });
    button.addEventListener("click", () => send(button, { url, page, name: title, video }));
    $("qualities").append(button);
  }
}

function showPlayed(found, tab) {
  const page = tab.url;
  $("media").hidden = found.length === 0;
  for (const { url, kind, size } of found) {
    const row = make("div", "", { className: "row" });
    const isStream = kind === "stream";
    const button = make("button", say(isStream ? "choose" : "load"));
    button.addEventListener("click", () =>
      isStream ? showQualities(url, tab) : send(button, { url, page }));
    row.append(
      make("span", nameOf(url), { className: "name", title: url }),
      make("small", isStream ? say("stream") : bytes(size)),
      button,
    );
    $("played").append(row);
  }
}

/** Runs in the page, so it may use nothing from here. */
function findFiles() {
  const KINDS = {
    videos: /\.(mp4|mkv|mov|avi|webm|m4v|wmv|flv|mpe?g|3gp)$/i,
    music: /\.(mp3|flac|wav|m4a|aac|ogg|opus|wma)$/i,
    documents: /\.(pdf|docx?|xlsx?|pptx?|od[tsp]|txt|rtf|csv|epub|mobi)$/i,
    programs: /\.(dmg|pkg|exe|msix?|deb|rpm|appimage|apk|flatpak|iso|img)$/i,
    archives: /\.(zip|tar|gz|tgz|bz2|xz|zst|7z|rar)$/i,
    pictures: /\.(jpe?g|png|gif|webp|svg|avif|heic|tiff?)$/i,
  };
  const found = new Map();
  const add = (address, given) => {
    let url;
    try {
      url = new URL(address, document.baseURI);
    } catch {
      return;
    }
    if (!/^https?:$/.test(url.protocol) || found.size >= 500) return;
    url.hash = "";
    const kind = Object.keys(KINDS).find((kind) => KINDS[kind].test(url.pathname)) ?? given;
    if (kind && !found.has(url.href)) found.set(url.href, { url: url.href, kind });
  };
  for (const link of document.querySelectorAll("a[href], area[href]")) {
    add(link.href, link.hasAttribute("download") ? "others" : undefined);
  }
  for (const player of document.querySelectorAll("video, audio, video source, audio source")) {
    if (player.src) add(player.src, player.closest("audio") ? "music" : "videos");
  }
  for (const image of document.images) {
    if (image.naturalWidth >= 200 && image.naturalHeight >= 200) add(image.currentSrc || image.src, "pictures");
  }
  return { files: [...found.values()], hasVideo: Boolean(document.querySelector("video")) };
}

function showFiles(files, page) {
  $("links").hidden = files.length === 0;
  if (files.length === 0) return;
  const chosen = new Set();
  const kinds = ["videos", "music", "documents", "programs", "archives", "pictures", "others"].filter((kind) =>
    files.some((file) => file.kind === kind));
  // Pictures are everywhere, and hardly ever what somebody is looking for.
  let kind = kinds[0];
  const visible = () => files.filter((file) => file.kind === kind);

  const update = () => {
    $("load").textContent = say("loadSome", chosen.size);
    $("load").disabled = chosen.size === 0;
    $("all").checked = visible().every(({ url }) => chosen.has(url));
  };
  const draw = () => {
    $("kinds").replaceChildren(...kinds.map((one) => {
      const count = files.filter((file) => file.kind === one).length;
      const button = make("button", `${say(one)} ${count}`);
      button.setAttribute("aria-pressed", String(one === kind));
      button.addEventListener("click", () => { kind = one; draw(); });
      return button;
    }));
    $("files").replaceChildren(...visible().map(({ url }) => {
      const label = make("label", "", { className: "row", title: url });
      const box = make("input", "", { type: "checkbox", checked: chosen.has(url) });
      box.addEventListener("change", () => {
        if (box.checked) chosen.add(url);
        else chosen.delete(url);
        update();
      });
      label.append(box, make("span", nameOf(url), { className: "name" }));
      return label;
    }));
    update();
  };
  $("all").addEventListener("change", () => {
    for (const { url } of visible()) {
      if ($("all").checked) chosen.add(url);
      else chosen.delete(url);
    }
    draw();
  });
  $("load").addEventListener("click", async () => {
    for (const url of [...chosen]) {
      if (!(await send($("load"), { url, page }))) return;
      chosen.delete(url);
    }
    draw();
    $("load").textContent = `\u2713 ${say("added")}`;
  });
  draw();
}

async function look() {
  const given = Number(new URLSearchParams(location.search).get("tab"));
  const tab = given
    ? await api.tabs.get(given)
    : (await api.tabs.query({ active: true, currentWindow: true }))[0];
  const app = await api.runtime.sendNativeMessage(HOST, { kind: "hello" }).catch(() => null);
  $("state").textContent = app ? say("connected", app.version) : say("missing");
  if (!tab || !/^https?:/.test(tab.url ?? "")) return;
  const key = `found-${tab.id}`;
  const played = (await api.storage.session.get({ [key]: [] }))[key];
  showPlayed(played, tab);
  // Some pages, such as the store of the browser, let nobody in.
  const target = { tabId: tab.id, allFrames: true };
  const frames = await api.scripting.executeScript({ target, func: findFiles }).catch(() => []);
  const results = frames.map((frame) => frame.result).filter(Boolean);
  const files = new Map(results.flatMap((result) => result.files).map((file) => [file.url, file]));
  for (const { url } of played) files.delete(url);
  showFiles([...files.values()], tab.url);
  if (!app) return;
  const stream = played.find(({ kind }) => kind === "stream");
  if (stream) return showQualities(stream.url, tab);
  if (!results.some((result) => result.hasVideo) || played.length > 0) return;
  $("video").hidden = false;
  $("videoTitle").textContent = say("video");
  if (ONLY_THERE.test(tab.url)) {
    $("videoState").textContent = say("onlyThere");
    return;
  }
  // Nothing has been played yet. The app can look into the page, which loads it once more, so the person decides.
  $("videoState").textContent = say("playFirst");
  const button = make("button", say("choose"));
  button.addEventListener("click", () => showQualities(tab.url, tab));
  $("qualities").append(button);
}

look();
