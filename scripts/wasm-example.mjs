// Serves the page of `wasm-wgpu-example`, or checks in headless Chrome that it draws.
//
//   node scripts/wasm-example.mjs serve [port]
//   node scripts/wasm-example.mjs check [backend...]
//
// Both serve `wasm-wgpu-example/web`, into which `just wasm-example` builds the module. `check`
// loads the page once for each backend, `webgpu`, `webgl`, or `cpu` (all three by default), with
// `?backend=<backend>&frames=<FRAMES>`. It fails when the page throws or logs an error, when the
// backend is unavailable, or when the last frame has fewer than `MIN_COLORS` colors, as a black or
// empty frame has. It reports each error in one line.
//
// `check` starts Chrome from `CHROME`, or from where Chrome, Chromium, or Brave is usually
// installed, and adds the flags in `CHROME_FLAGS`. It needs Node 22 or newer, which has
// `WebSocket`.

import { spawn } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { extname, join, resolve, sep } from "node:path";

const WEB = resolve(import.meta.dirname, "../wasm-wgpu-example/web");
/// The frames that each backend draws before the check reads the last one.
const FRAMES = 5;
/// The colors that the last frame must have at least. The gallery has thousands.
const MIN_COLORS = 64;
/// How long a backend may take to draw its frames.
const TIMEOUT_MS = 120_000;
const BACKENDS = ["webgpu", "webgl", "cpu"];

const TYPES = {
  ".html": "text/html",
  ".js": "text/javascript",
  ".wasm": "application/wasm",
};

/// Serves the files in `WEB` on `port`, on 127.0.0.1 only. Port 0 picks a free port.
function serve(port) {
  const server = createServer((request, response) => {
    const path = decodeURIComponent(new URL(request.url, "http://localhost").pathname);
    // The browser asks for an icon, which the page doesn't have, and logs a 404 as an error.
    if (path === "/favicon.ico") {
      response.writeHead(204).end();
      return;
    }
    const file = resolve(WEB, "." + (path.endsWith("/") ? path + "index.html" : path));
    if (!file.startsWith(WEB + sep) || !existsSync(file)) {
      response.writeHead(404).end();
      return;
    }
    response.writeHead(200, {
      "Content-Type": TYPES[extname(file)] ?? "application/octet-stream",
    });
    response.end(readFileSync(file));
  });
  return new Promise((done) => server.listen(port, "127.0.0.1", () => done(server)));
}

/// The Chrome to start: `CHROME`, or the first one found where it is usually installed.
function findChrome() {
  if (process.env.CHROME) {
    return process.env.CHROME;
  }
  const candidates = [
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    "/Applications/Chromium.app/Contents/MacOS/Chromium",
    "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
    ...["google-chrome", "google-chrome-stable", "chromium", "chromium-browser"].flatMap(
      (name) => (process.env.PATH ?? "").split(":").map((dir) => join(dir, name)),
    ),
  ];
  const found = candidates.find((path) => existsSync(path));
  if (!found) {
    throw new Error("no Chrome found, set CHROME to its executable");
  }
  return found;
}

/// Starts headless Chrome with a fresh profile, and resolves to it and the WebSocket URL of its
/// DevTools protocol.
function startChrome(profile) {
  const flags = [
    "--headless=new",
    "--remote-debugging-port=0",
    `--user-data-dir=${profile}`,
    "--no-first-run",
    "--no-default-browser-check",
    "--enable-unsafe-webgpu",
    // Lets WebGL2 run on SwiftShader, the CPU's GL, where there is no GPU.
    "--enable-unsafe-swiftshader",
    // Chrome's sandbox needs user namespaces, which CI runners and containers often forbid.
    ...(process.platform === "linux" ? ["--no-sandbox"] : []),
    ...(process.env.CHROME_FLAGS ?? "").split(" ").filter(Boolean),
    "about:blank",
  ];
  const chrome = spawn(findChrome(), flags, { stdio: ["ignore", "ignore", "pipe"] });
  return new Promise((done, fail) => {
    let output = "";
    chrome.stderr.on("data", (data) => {
      output += data;
      const url = output.match(/DevTools listening on (ws:\/\/\S+)/)?.[1];
      if (url) {
        done({ chrome, url });
      }
    });
    chrome.on("exit", (code) => fail(new Error(`Chrome exited with ${code}:\n${output}`)));
  });
}

/// A connection to Chrome's DevTools protocol.
class DevTools {
  #socket;
  #nextId = 1;
  #pending = new Map();
  #listeners = [];

  static async connect(url) {
    const socket = new WebSocket(url);
    await new Promise((done, fail) => {
      socket.onopen = done;
      socket.onerror = () => fail(new Error(`cannot connect to ${url}`));
    });
    return new DevTools(socket);
  }

  constructor(socket) {
    this.#socket = socket;
    socket.onmessage = (event) => {
      const message = JSON.parse(event.data);
      const pending = this.#pending.get(message.id);
      if (pending) {
        this.#pending.delete(message.id);
        message.error
          ? pending.fail(new Error(`${pending.method}: ${message.error.message}`))
          : pending.done(message.result);
      } else if (message.method) {
        this.#listeners.forEach((listener) => listener(message));
      }
    };
  }

  /// Sends the command `method`, to the page of `sessionId` if given, and resolves to its result.
  send(method, params = {}, sessionId = undefined) {
    const id = this.#nextId++;
    this.#socket.send(JSON.stringify({ id, method, params, sessionId }));
    return new Promise((done, fail) => this.#pending.set(id, { method, done, fail }));
  }

  /// Calls `listener` with every event.
  listen(listener) {
    this.#listeners.push(listener);
  }

  close() {
    this.#socket.close();
  }
}

/// One line of an exception or of a console message's first argument: the message and the
/// first frame of its stack.
function oneLine(text) {
  const lines = String(text).split("\n");
  const frame = lines.find((line) => line.trim().startsWith("at "));
  return [lines[0], frame?.trim()].filter(Boolean).join(" ");
}

/// The state of the page: its first error, the checked backend, and, once the view kept its last
/// frame, how many colors the frame has, counted up to `MIN_COLORS`.
const PAGE_STATE = `(async () => {
  const state = {
    error: document.body.dataset.error,
    chosen: document.querySelector("input[name=backend]:checked")?.value,
  };
  const snapshot = document.querySelector("canvas[data-snapshot]")?.dataset.snapshot;
  if (!snapshot) {
    return state;
  }
  const image = new Image();
  image.src = snapshot;
  await image.decode();
  const canvas = new OffscreenCanvas(image.width, image.height);
  const context = canvas.getContext("2d");
  context.drawImage(image, 0, 0);
  const pixels = new Uint32Array(context.getImageData(0, 0, image.width, image.height).data.buffer);
  const colors = new Set();
  for (let i = 0; i < pixels.length && colors.size < ${MIN_COLORS}; i++) {
    colors.add(pixels[i]);
  }
  return { ...state, colors: colors.size };
})()`;

/// Loads the page with `backend` in a new tab, and resolves to the problems found, empty if the
/// page drew its frames without any.
async function checkBackend(devTools, origin, backend) {
  const { targetId } = await devTools.send("Target.createTarget", { url: "about:blank" });
  const { sessionId } = await devTools.send("Target.attachToTarget", { targetId, flatten: true });
  const errors = new Set();
  devTools.listen((message) => {
    if (message.sessionId !== sessionId) {
      return;
    }
    const { method, params } = message;
    if (method === "Runtime.exceptionThrown") {
      const details = params.exceptionDetails;
      errors.add(oneLine(details.exception?.description ?? details.text));
    } else if (method === "Runtime.consoleAPICalled" && params.type === "error") {
      const first = params.args[0];
      errors.add(oneLine(first?.value ?? first?.description ?? ""));
    } else if (method === "Log.entryAdded" && params.entry.level === "error") {
      errors.add(oneLine(`${params.entry.text} ${params.entry.url ?? ""}`));
    }
  });
  await devTools.send("Runtime.enable", {}, sessionId);
  await devTools.send("Log.enable", {}, sessionId);
  const url = `${origin}/?backend=${backend}&frames=${FRAMES}`;
  await devTools.send("Page.navigate", { url }, sessionId);

  const problems = [];
  const deadline = Date.now() + TIMEOUT_MS;
  let state = {};
  while (Date.now() < deadline && errors.size === 0 && state.colors === undefined) {
    await new Promise((done) => setTimeout(done, 500));
    const { result } = await devTools.send(
      "Runtime.evaluate",
      { expression: PAGE_STATE, awaitPromise: true, returnByValue: true },
      sessionId,
    );
    state = result.value ?? {};
    if (state.error) {
      errors.add(state.error);
    }
  }
  problems.push(...errors);
  if (errors.size === 0) {
    if (state.colors === undefined) {
      problems.push(`no frame after ${TIMEOUT_MS / 1000} s`);
    } else if (state.chosen !== backend) {
      problems.push(`${backend} is unavailable, the page chose ${state.chosen}`);
    } else if (state.colors < MIN_COLORS) {
      problems.push(`the last frame has ${state.colors} colors, fewer than ${MIN_COLORS}`);
    }
  }
  await devTools.send("Target.closeTarget", { targetId });
  return problems;
}

/// Checks each of `backends`, prints the result, and resolves to whether all passed.
async function check(backends) {
  const unknown = backends.filter((backend) => !BACKENDS.includes(backend));
  if (unknown.length > 0) {
    throw new Error(`unknown backends ${unknown.join(", ")}, use ${BACKENDS.join(", ")}`);
  }
  const server = await serve(0);
  const origin = `http://127.0.0.1:${server.address().port}`;
  const profile = mkdtempSync(join(tmpdir(), "wasm-example-chrome-"));
  const { chrome, url } = await startChrome(profile);
  chrome.removeAllListeners("exit");
  const devTools = await DevTools.connect(url);
  let passed = true;
  try {
    for (const backend of backends) {
      const problems = await checkBackend(devTools, origin, backend);
      console.log(`${backend}: ${problems.length === 0 ? "ok" : "FAILED"}`);
      problems.slice(0, 5).forEach((problem) => console.log(`  ${problem}`));
      if (problems.length > 5) {
        console.log(`  and ${problems.length - 5} more`);
      }
      passed &&= problems.length === 0;
    }
  } finally {
    devTools.close();
    chrome.kill();
    server.close();
    await new Promise((done) => chrome.on("exit", done));
    rmSync(profile, { recursive: true, force: true });
  }
  return passed;
}

const [command, ...args] = process.argv.slice(2);
if (command === "serve") {
  const server = await serve(Number(args[0] ?? 8000));
  console.log(`Serving ${WEB} at http://127.0.0.1:${server.address().port}/`);
} else if (command === "check") {
  process.exitCode = (await check(args.length > 0 ? args : BACKENDS)) ? 0 : 1;
} else {
  console.error("usage: wasm-example.mjs serve [port] | check [webgpu|webgl|cpu...]");
  process.exitCode = 2;
}
