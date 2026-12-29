// browser.mjs <language> <extension> <picture>: loads the extension, clicks a download and pictures the popup.
import { chromium } from "playwright";
import { homedir } from "node:os";

const [language, extension, picture] = process.argv.slice(2);
// The folder that Downspout looks for, because that is where it says to Chromium where the program is.
const browser = await chromium.launchPersistentContext(`${homedir()}/.config/chromium`, {
  channel: "chromium",
  headless: false,
  viewport: { width: 380, height: 590 },
  deviceScaleFactor: 2,
  args: [`--disable-extensions-except=${extension}`, `--load-extension=${extension}`, `--lang=${language}`],
});
const worker = browser.serviceWorkers()[0] ?? (await browser.waitForEvent("serviceworker"));
const page = await browser.newPage();
await page.goto("http://127.0.0.1:8000/");
await page.waitForTimeout(3000);
const tab = await worker.evaluate(async () => (await chrome.tabs.query({ url: "http://127.0.0.1/*" }))[0].id);
const popup = await browser.newPage();
await popup.goto(`chrome-extension://${new URL(worker.url()).host}/popup.html?tab=${tab}`);
await popup.locator("#qualities button").nth(3).waitFor({ timeout: 30000 }).catch((error) => console.error(error.message));
await popup.locator("#files input").nth(1).check();
await popup.locator("#files input").nth(2).check();
await popup.mouse.move(0, 0);
await popup.locator("body").screenshot({ path: picture });
console.log(await popup.locator("body").innerText());
await page.click("#file");
await page.waitForTimeout(6000);
await browser.close();
