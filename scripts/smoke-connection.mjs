import { once } from "node:events";
import net from "node:net";
import { setTimeout as delay } from "node:timers/promises";

// Retry only the TCP open. Never replay a hello or a command after a connection.
export async function connectLoopback(port, checkAlive, timeout = 10000) {
  const deadline = performance.now() + timeout;
  let lastError;
  let attempts = 0;
  while (performance.now() < deadline) {
    checkAlive();
    const remaining = Math.max(1, Math.ceil(deadline - performance.now()));
    const socket = net.createConnection({ host: "127.0.0.1", port });
    attempts++;
    try {
      await once(socket, "connect", { signal: AbortSignal.timeout(remaining) });
      return socket;
    } catch (error) {
      socket.destroy();
      if (error.name === "AbortError") break;
      if (error.code !== "ECONNREFUSED") throw error;
      lastError = error;
      checkAlive();
      await delay(Math.min(100, Math.max(0, deadline - performance.now())));
    }
  }
  checkAlive();
  throw new Error(
    `Timed out connecting to 127.0.0.1:${port} after ${attempts} attempt(s) in ${timeout} ms`,
    { cause: lastError },
  );
}
