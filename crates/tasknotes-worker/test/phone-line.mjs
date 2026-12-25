import http from "node:http";
import net from "node:net";
import { Transform } from "node:stream";

/** Passes everything on later, and no faster than `bytesPerSecond`. */
function slow(ms, bytesPerSecond) {
  let free = 0;
  let last = Promise.resolve();
  return new Transform({
    transform(chunk, _, done) {
      const now = performance.now();
      free = Math.max(free, now) + (chunk.length / bytesPerSecond) * 1000;
      const at = free + ms;
      last = last.then(async () => {
        await new Promise((later) => setTimeout(later, Math.max(0, at - performance.now())));
        this.push(chunk);
      });
      // The next chunk is taken once this one is on the line, not once it arrived.
      setTimeout(done, Math.max(0, free - now));
    },
    flush(done) {
      void last.then(() => done());
    },
  });
}

/**
 * A browser's own way to the network, which can be cut: every connection
 * drops and no new one is made (it goes by a name, as WebKit takes no proxy
 * to a loopback address), open WebSockets included (Playwright's
 * `setOffline` leaves those, and a Web Worker's, alone).
 * `delay` (ms, there and back) and `bytesPerSecond` make it as slow as a
 * phone's.
 */
export async function phoneLine({ delay = 0, bytesPerSecond = Infinity } = {}) {
  const open = new Set();
  let cut = false;
  // The fake Google speaks plain HTTP; the website never does.
  const proxy = http.createServer((asked, answer) => {
    if (cut) return answer.destroy();
    asked.pipe(http.request(asked.url.replace("google.test", "127.0.0.1"), { method: asked.method, headers: asked.headers }, (found) => {
      answer.writeHead(found.statusCode, found.headers);
      (delay === 0 ? found : found.pipe(slow(delay, bytesPerSecond))).pipe(answer);
    }).on("error", () => answer.destroy()));
  });
  proxy.on("connect", (request, socket) => {
    if (cut) return socket.destroy();
    const [host, port] = request.url.split(":");
    const far = net.connect(Number(port), host.endsWith(".test") ? "127.0.0.1" : host, () => {
      socket.write("HTTP/1.1 200 OK\r\n\r\n");
      if (delay === 0) far.pipe(socket).pipe(far);
      else {
        far.pipe(slow(delay / 2, bytesPerSecond)).pipe(socket);
        socket.pipe(slow(delay / 2, bytesPerSecond)).pipe(far);
      }
    });
    for (const end of [socket, far]) {
      open.add(end);
      end.on("error", () => {});
      end.on("close", () => { open.delete(end); socket.destroy(); far.destroy(); });
    }
  });
  await new Promise((ready) => proxy.listen(0, "127.0.0.1", ready));
  // A test that failed leaves it open: the run still ends.
  proxy.unref();
  return {
    address: `http://127.0.0.1:${proxy.address().port}`,
    cut: () => { cut = true; for (const end of open) end.destroy(); },
    mend: () => { cut = false; },
    close: () => { for (const end of open) end.destroy(); proxy.close(); },
  };
}
