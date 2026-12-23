// Local Chromium layout and keyboard qualification. Keep the browser sandbox enabled.
import { spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import assert from "node:assert/strict";

const [binary, report, output] = process.argv.slice(2).map(path => resolve(path));
mkdirSync(output);
const child = spawn(binary, [
  "--headless", "--no-first-run", "--disable-background-networking",
  "--disable-component-update", "--disable-sync", "--remote-debugging-pipe",
  `--user-data-dir=${output}/profile`, "about:blank",
], { stdio: ["ignore", "ignore", "pipe", "pipe", "pipe"] });

let stderr = "";
let buffer = "";
let nextId = 0;
const pending = new Map();
child.stderr.on("data", data => { stderr = (stderr + data).slice(-8192); });
child.stdio[3].on("error", () => {});
child.stdio[4].setEncoding("utf8");
child.stdio[4].on("data", data => {
  buffer += data;
  let end;
  while ((end = buffer.indexOf("\0")) !== -1) {
    const message = JSON.parse(buffer.slice(0, end));
    buffer = buffer.slice(end + 1);
    const handler = pending.get(message.id);
    if (handler) {
      pending.delete(message.id);
      handler(message);
    }
  }
});
function send(method, params = {}, sessionId) {
  return new Promise((resolve, reject) => {
    const id = ++nextId;
    const timer = setTimeout(() => { pending.delete(id); reject(new Error("Browser response timed out")); }, 4000);
    pending.set(id, response => {
      clearTimeout(timer);
      if (response.error) reject(new Error(response.error.message));
      else resolve(response.result);
    });
    child.stdio[3].write(JSON.stringify({ id, method, params, sessionId }) + "\0");
  });
}
const exited = new Promise(resolve => {
  child.once("error", resolve);
  child.once("exit", resolve);
});
const results = [];
let started = false;

async function press(call, key) {
  // Use Chromium's character-producing keyDown for Enter, like Playwright.
  // A raw Tab changes focus without inserting any character.
  const base = { key, code: key, windowsVirtualKeyCode: key === "Tab" ? 9 : 13 };
  const down = key === "Enter"
    ? { type: "keyDown", text: "\r", unmodifiedText: "\r" }
    : { type: "rawKeyDown" };
  await call("Input.dispatchKeyEvent", { ...base, ...down });
  await call("Input.dispatchKeyEvent", { ...base, type: "keyUp" });
}

const pause = () => new Promise(resolve => setTimeout(resolve, 25));

async function checkViewport(width, row) {
  // Each width starts with a new document. An expanded case from the previous
  // width must never become the starting state for the next keyboard check.
  const { targetId } = await send("Target.createTarget", { url: "about:blank" });
  try {
    const { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
    const call = (method, params) => send(method, params, sessionId);
    const evaluate = async expression => {
      const reply = await call("Runtime.evaluate", { expression, returnByValue: true });
      if (reply.exceptionDetails) throw new Error("Report inspection failed at " + row.stage);
      return reply.result.value;
    };
    await call("Network.enable");
    await call("Network.emulateNetworkConditions", { offline: true, latency: 0, downloadThroughput: 0, uploadThroughput: 0 });
    await call("Page.enable");
    await call("Page.bringToFront");
    await call("Emulation.setDeviceMetricsOverride", { width, height: 900, deviceScaleFactor: 1, mobile: false });
    row.stage = "navigation";
    const navigation = await call("Page.navigate", { url: pathToFileURL(report).href });
    assert(!navigation.errorText, "Cannot load the local report");
    const summary = "document.querySelector('details.case > summary')";
    let ready = false;
    for (let attempt = 0; attempt < 60 && !ready; attempt++) {
      ready = await evaluate(`document.readyState === 'complete' && Boolean(${summary})`);
      if (!ready) await pause();
    }
    assert(ready, "Report did not finish loading");
    assert.equal(await evaluate(`${summary}.parentElement.open`), false, "Case was already open");

    row.stage = "tab";
    await evaluate("document.querySelector('nav a:last-child').focus()");
    await press(call, "Tab");
    assert(await evaluate(`document.activeElement === ${summary}`), "Case summary was not reachable by Tab");
    row.tab_reachable = true;

    row.stage = "enter";
    await evaluate(`(() => {
      const node = ${summary};
      window.__gateKeyboardTrace = [];
      for (const name of ["keydown", "keypress", "keyup", "click"]) {
        node.addEventListener(name, event => {
          window.__gateKeyboardTrace.push({ type: event.type, trusted: event.isTrusted });
        }, { once: true, passive: true });
      }
    })()`);
    await press(call, "Enter");
    let open = false;
    for (let attempt = 0; attempt < 24 && !open; attempt++) {
      open = await evaluate(`${summary}.parentElement.open`);
      if (!open) await pause();
    }
    row.events = await evaluate("window.__gateKeyboardTrace");
    assert(open, "Enter did not expand the case");
    assert(row.events.some(e => e.type === "keydown" && e.trusted), "No trusted keydown reached the case");
    row.keyboard_expand = true;

    row.stage = "layout";
    const layout = await evaluate(`(() => {
      const item = ${summary}.parentElement;
      const ids = [...item.querySelectorAll("code")];
      return {
        viewport: innerWidth,
        pageWidth: document.documentElement.scrollWidth,
        bodyVisible: Boolean(item.querySelector("p")?.getClientRects().length),
        idsReadable: ids.length > 0 && ids.every(node => {
          const rects = [...node.getClientRects()];
          return rects.length > 0 && rects.every(rect =>
            rect.left >= 0 && rect.width <= innerWidth && rect.right <= innerWidth);
        })
      };
    })()`);
    row.layout = layout;
    assert.equal(layout.viewport, width);
    assert(layout.bodyVisible, "Expanded case has no visible content");
    assert(layout.pageWidth <= width && layout.idsReadable, "Report overflowed or clipped a case identifier");
    row.horizontal_overflow = false;
    row.stage = "complete";
    row.status = "PASS";
  } finally {
    await send("Target.closeTarget", { targetId });
  }
}

try {
  const browser = await Promise.race([send("Browser.getVersion"), exited.then(() => { throw new Error("Browser exited during startup"); })]);
  started = true;
  for (const width of [1280, 375]) {
    const row = { width, height: 900, stage: "startup", status: "FAIL" };
    results.push(row);
    try {
      await checkViewport(width, row);
    } catch (error) {
      row.status = "FAIL";
      row.diagnostic = error.message;
    }
  }
  const failed = results.find(row => row.status !== "PASS");
  console.log(JSON.stringify({ status: failed ? "FAIL" : "PASS", browser: browser.product,
    viewports: results, diagnostic: failed?.diagnostic }));
  process.exitCode = failed ? 1 : 0;
} catch (error) {
  const blocked = !started && (/Operation not permitted|No usable sandbox|failed to launch/i.test(stderr) || !!child.exitCode);
  console.log(JSON.stringify({ status: blocked ? "BLOCKED" : "FAIL", browser: "Chromium", viewports: results,
    attempted_widths: [1280, 375], diagnostic: blocked && /Operation not permitted/.test(stderr)
      ? "Browser startup reported Operation not permitted" : error.message }));
  process.exitCode = blocked ? 3 : 1;
} finally {
  child.kill();
  writeFileSync(`${output}/browser.stderr`, stderr);
}
