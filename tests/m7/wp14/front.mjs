// localrun.sh's TLS front: the bed's edge answers only for its host `cw.example` over https (`__Host-` cookies, the
// SP's entity `https://cw.example`), and samlbed's front (`tests/samlbed/run.sh`'s driver edit) renames a request's
// host to `cw.example` when it carries `x-cw-host`. This serves https with a self-signed certificate for cw.example and
// passes every request, unchanged but for that header, to the bed's front on 127.0.0.1:<bed port>; replies pass back
// unchanged (each `set-cookie` kept). Chromium reaches it with `--host-resolver-rules=MAP cw.example 127.0.0.1:<port>`,
// node's fetch at `https://127.0.0.1:<port>`.
//   node tests/m7/wp14/front.mjs <port> <bed port>
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { request } from "node:http";
import { createServer } from "node:https";
import { tmpdir } from "node:os";
import { join } from "node:path";

const [PORT, BED] = process.argv.slice(2).map(Number);
const tls = mkdtempSync(join(tmpdir(), "wp14front-"));
execFileSync("openssl", ["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1", "-subj", "/CN=cw.example",
  "-addext", "subjectAltName=DNS:cw.example", "-keyout", `${tls}/key.pem`, "-out", `${tls}/cert.pem`], { stdio: "ignore" });
const key = readFileSync(`${tls}/key.pem`), cert = readFileSync(`${tls}/cert.pem`);
rmSync(tls, { recursive: true });

createServer({ key, cert }, (req, res) => {
  const up = request({ host: "127.0.0.1", port: BED, method: req.method, path: req.url,
    headers: { ...req.headers, host: `127.0.0.1:${BED}`, "x-cw-host": "1" } }, (r) => {
    res.writeHead(r.statusCode, r.rawHeaders);
    r.pipe(res);
  });
  up.on("error", (e) => { res.writeHead(502); res.end(`front: ${e.message}\n`); });
  req.pipe(up);
}).listen(PORT, "127.0.0.1", () => console.log(`front on https://127.0.0.1:${PORT} -> 127.0.0.1:${BED}`));
