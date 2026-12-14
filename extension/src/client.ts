import { timingSafeEqual } from "node:crypto";
import * as net from "node:net";
import * as fs from "node:fs/promises";
import { spawn, execFile } from "node:child_process";
import { promisify } from "node:util";
import * as path from "node:path";
import * as os from "node:os";
import {
  parseEndpoint,
  VERSION,
  companionNeedsUpgrade,
  WorkspaceMetadata,
  truncateUtf8,
  Catalogue,
  CompanionAction,
  parseCatalogue,
  parsePullReview,
  PanelResult,
  PullKey,
  PullReview,
} from "./protocol";

const run = promisify(execFile);
// All profiles and stable extension versions share this per-login runtime directory.
export async function runtimeDirectory(testRoot?: string): Promise<string> {
  const system32 = path.join(
    process.env.SystemRoot ?? "C:\\Windows",
    "System32",
  );
  let session: string;
  if (process.platform === "win32") {
    const { stdout } = await run(
      path.join(system32, "WindowsPowerShell", "v1.0", "powershell.exe"),
      [
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        "[System.Diagnostics.Process]::GetCurrentProcess().SessionId",
      ],
    );
    session = stdout.trim();
    if (!/^\d+$/.test(session))
      throw new Error("Cannot identify desktop session");
  } else session = String(process.getuid?.() ?? "local");
  const dir = path.join(
    testRoot ?? os.homedir(),
    ".native-workspace-switcher",
    session,
  );
  const parent = path.dirname(dir);
  await fs.mkdir(parent, { recursive: true, mode: 0o700 });
  const base = await fs.lstat(parent);
  if (
    !base.isDirectory() ||
    base.isSymbolicLink() ||
    (process.platform !== "win32" && base.uid !== process.getuid?.())
  )
    throw new Error("Unsafe runtime parent");
  await fs.mkdir(dir, { recursive: true, mode: 0o700 });
  const stat = await fs.lstat(dir);
  if (stat.isSymbolicLink() || !stat.isDirectory())
    throw new Error("Unsafe runtime directory");
  if (process.platform === "win32") {
    const { stdout } = await run(path.join(system32, "whoami.exe"), [
      "/user",
      "/fo",
      "csv",
      "/nh",
    ]);
    const sid = stdout.match(/S-1-\d+(?:-\d+)+/)?.[0];
    if (!sid) throw new Error("Cannot identify current user");
    await run(path.join(system32, "icacls.exe"), [
      dir,
      "/inheritance:r",
      "/grant:r",
      `*${sid}:(OI)(CI)F`,
    ]);
  } else {
    if (stat.uid !== process.getuid?.())
      throw new Error("Runtime directory has a different owner");
    await fs.chmod(dir, 0o700);
  }
  return dir;
}

export class CompanionClient {
  private socket?: net.Socket;
  private retry?: NodeJS.Timeout;
  private heartbeat?: NodeJS.Timeout;
  private stopped = false;
  private connecting = false;
  private authenticated = false;
  private metadata?: WorkspaceMetadata;
  private backoff = 500;
  private lastLaunch = 0;
  private forceLaunch = false;
  private restartPending = false;
  private nextRequest = 0;
  private pending = new Map<
    number,
    {
      resolve: (catalogue: Catalogue) => void;
      reject: (error: Error) => void;
      timer: NodeJS.Timeout;
    }
  >();
  constructor(
    private readonly dir: string,
    private readonly executable: string,
    private readonly log: (message: string) => void,
    private readonly action: (action: CompanionAction) => void,
  ) {}
  start(): void {
    this.heartbeat = setInterval(() => this.sendMetadata(false), 15_000);
    void this.connect();
  }
  update(metadata: WorkspaceMetadata): void {
    this.metadata = metadata;
    this.sendMetadata(true);
  }
  private sendMetadata(fresh: boolean): void {
    if (!this.authenticated || !this.metadata) return;
    // A heartbeat must never relearn a native handle from an old focus event.
    this.send({
      type: "register",
      ...this.metadata,
      name: truncateUtf8(this.metadata.name || "Empty Window", 1024),
      detail: truncateUtf8(this.metadata.detail, 8192),
      branch: truncateUtf8(this.metadata.branch, 4096),
      focused: fresh && this.metadata.focused,
      observedAt: fresh ? this.metadata.observedAt : 0,
    });
  }
  private send(value: unknown): void {
    this.socket?.write(JSON.stringify(value) + "\n");
  }
  private async connect(): Promise<void> {
    if (this.stopped || this.connecting) return;
    this.connecting = true;
    const forceLaunch = this.forceLaunch;
    this.forceLaunch = false;
    try {
      let endpoint;
      try {
        endpoint = parseEndpoint(
          await fs.readFile(path.join(this.dir, "endpoint.json"), "utf8"),
        );
      } catch {
        await this.launch(forceLaunch);
        throw new Error("Waiting for companion");
      }
      await new Promise<void>((resolve, reject) => {
        const socket = net.createConnection({
          host: "127.0.0.1",
          port: endpoint.port,
        });
        if (this.stopped) {
          socket.destroy();
          return reject(new Error("Client stopped"));
        }
        this.socket = socket;
        socket.setEncoding("utf8");
        let buffer = "";
        const handshake = setTimeout(
          () => socket.destroy(new Error("Companion handshake timed out")),
          5000,
        );
        socket.on("connect", () =>
          this.send({ type: "hello", version: VERSION, token: endpoint.token }),
        );
        socket.once("close", () => clearTimeout(handshake));
        socket.on("data", (data) => {
          if (this.stopped || this.socket !== socket) return;
          buffer += data.toString("utf8");
          if (Buffer.byteLength(buffer) > 1024 * 1024) {
            socket.destroy();
            return;
          }
          let newline: number;
          while ((newline = buffer.indexOf("\n")) >= 0) {
            const line = buffer.slice(0, newline);
            buffer = buffer.slice(newline + 1);
            try {
              const message = JSON.parse(line) as {
                type: string;
                action?: string;
                features?: string[];
                proof?: string;
                version?: string;
                requestId?: number;
                uri?: string;
                message?: string;
                reviewId?: string;
                review?: unknown;
                pull?: PullKey;
                reveal?: boolean;
              };
              if (message.type === "ready") {
                // A stale endpoint may point at a reused port. Require an independent
                // server secret before sending any registration data or accepting actions.
                if (
                  endpoint.proof &&
                  (typeof message.proof !== "string" ||
                    !/^[a-f0-9]{64}$/.test(message.proof) ||
                    !timingSafeEqual(
                      Buffer.from(endpoint.proof, "hex"),
                      Buffer.from(message.proof, "hex"),
                    ))
                ) {
                  socket.destroy(new Error("Companion identity check failed"));
                  return;
                }
                if (
                  !message.features?.includes("popover") ||
                  companionNeedsUpgrade(message.version)
                ) {
                  // Older peers remain wire-compatible; replace their companion
                  // before sending new registration fields or repository requests.
                  this.send({ type: "restart" });
                  setTimeout(
                    () => socket.destroy(new Error("Upgrading companion")),
                    200,
                  );
                  return;
                }
                if (!endpoint.proof) {
                  socket.destroy(new Error("Missing companion proof"));
                  return;
                }
                this.authenticated = true;
                clearTimeout(handshake);
                this.backoff = 500;
                this.sendMetadata(false);
                this.action({ action: "refresh" });
                resolve();
              } else if (
                message.type === "catalogue" &&
                this.authenticated &&
                typeof message.requestId === "number"
              ) {
                const request = this.pending.get(message.requestId);
                if (request) {
                  clearTimeout(request.timer);
                  this.pending.delete(message.requestId);
                  try {
                    request.resolve(parseCatalogue(message));
                  } catch {
                    request.reject(
                      new Error("Invalid repository list from companion"),
                    );
                  }
                }
              } else if (
                message.type === "action" &&
                this.authenticated &&
                message.action
              ) {
                if (message.action === "quit") {
                  this.stopped = true;
                  clearTimeout(this.retry);
                  clearInterval(this.heartbeat);
                }
                this.action({
                  action: message.action,
                  requestId: message.requestId,
                  pull: message.pull,
                  uri: message.uri,
                  message: message.message,
                  reviewId: message.reviewId,
                  review: parsePullReview(message.review),
                  reveal: message.reveal === true,
                });
              }
            } catch {
              socket.destroy(new Error("Invalid companion response"));
            }
          }
        });
        socket.on("error", reject);
        socket.on("close", () => {
          const restarting = this.restartPending;
          this.restartPending = false;
          this.authenticated = false;
          this.rejectPending();
          reject(new Error("Companion disconnected"));
          if (restarting) this.forceLaunch = true;
          this.schedule(restarting ? 250 : undefined);
        });
      });
    } catch {
      this.log("Companion unavailable. Retrying connection.");
      try {
        await this.launch(forceLaunch);
      } catch {
        this.log("Could not start the companion.");
      }
      this.schedule();
    } finally {
      this.connecting = false;
    }
  }
  private schedule(delay = this.backoff + Math.random() * 250): void {
    if (this.stopped || this.retry) return;
    this.retry = setTimeout(() => {
      this.retry = undefined;
      void this.connect();
    }, delay);
    this.backoff = Math.min(this.backoff * 2, 30_000);
  }
  private async launch(force = false): Promise<void> {
    if (this.stopped || (!force && Date.now() - this.lastLaunch < 10_000))
      return;
    this.lastLaunch = Date.now();
    await fs.access(this.executable);
    if (this.stopped) return;
    const child = spawn(this.executable, ["--runtime", this.dir], {
      cwd: path.dirname(this.executable),
      detached: true,
      stdio: "ignore",
      windowsHide: true,
    });
    child.on("error", () => this.log("Companion launch failed."));
    child.unref();
  }
  restart(): void {
    if (this.authenticated) {
      this.restartPending = true;
      this.send({ type: "restart" });
      this.socket?.end();
    } else void this.connect();
  }
  list(): Promise<Catalogue> {
    if (!this.authenticated)
      return Promise.reject(
        new Error("The companion is connecting. Try again in a moment."),
      );
    const requestId = ++this.nextRequest;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(requestId);
        reject(new Error("The companion did not return the repository list."));
      }, 5000);
      this.pending.set(requestId, { resolve, reject, timer });
      this.send({ type: "list", requestId });
    });
  }
  select(kind: "open" | "recent", id: string): void {
    if (!this.authenticated)
      throw new Error("The companion is reconnecting. Try again in a moment.");
    this.send({ type: "select", kind, id });
  }
  pullSessionChanged(): void {
    if (this.authenticated) this.send({ type: "pullsessionchanged" });
  }
  publishPanel(requestId: number, result: PanelResult): void {
    if (!this.authenticated) return;
    // Keep frames under 32 KiB even with escaped UTF-8 titles.
    const { rows, notice, signIn } = result;
    for (let i = 0; i < rows.length; i += 8) {
      this.send({
        type: "pullpage",
        requestId,
        rows: rows.slice(i, i + 8),
        done: false,
      });
    }
    this.send({
      type: "pullpage",
      requestId,
      rows: [],
      done: true,
      notice,
      signIn,
      pendingChecks: result.pendingChecks,
      retryable: result.retryable,
    });
  }
  routePullReview(review: PullReview): void {
    if (!this.authenticated)
      throw new Error("The companion disconnected. Try again.");
    this.send({ type: "pullreview", review });
  }
  cancelPullReview(id: string): void {
    if (this.authenticated) this.send({ type: "cancelpullreview", id });
  }
  clearHistory(): void {
    if (this.authenticated) this.send({ type: "clearhistory" });
  }
  showPopover(search = true): void {
    if (!this.authenticated)
      throw new Error("The companion is connecting. Try again in a moment.");
    this.send({ type: "show", search });
  }
  private rejectPending(): void {
    for (const request of this.pending.values()) {
      clearTimeout(request.timer);
      request.reject(new Error("Companion disconnected"));
    }
    this.pending.clear();
  }
  dispose(): void {
    this.stopped = true;
    this.rejectPending();
    clearTimeout(this.retry);
    clearInterval(this.heartbeat);
    if (this.authenticated) this.send({ type: "unregister" });
    this.socket?.end();
    this.socket?.destroy();
  }
}
