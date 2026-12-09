// Hubchat Web release packaging archive check (.github/ci/web/package.sh):
// under `set -euo pipefail`, piping `tar -tzf` directly into `grep -qx` lets
// grep exit on the first match (`./index.html`) while tar is still writing a
// long listing, causing SIGPIPE (exit 141) and a false "has no index.html"
// failure (Hubchat 1.7.3 CI run 48338223563 attempt 1).
//   node --test tools/web-package-archive.test.ts
import test from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";

const root = path.resolve(import.meta.dirname, "..");
const packageScript = path.join(root, ".github", "ci", "web", "package.sh");

function findBash(): string {
  if (process.platform === "win32") {
    for (const p of [
      "C:\\Program Files\\Git\\bin\\bash.exe",
      "C:\\Program Files\\Git\\usr\\bin\\bash.exe",
    ]) {
      if (fs.existsSync(p)) return p;
    }
  }
  return "bash";
}

function runPackageStaticStage(opts: { extraFiles: number; omitIndexFromTar?: boolean }) {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "hc-pkg-archive-"));
  try {
    const dist = path.join(tmp, "dist");
    const out = path.join(tmp, "out");
    const bin = path.join(tmp, "bin");
    fs.mkdirSync(dist, { recursive: true });
    fs.mkdirSync(out, { recursive: true });
    fs.mkdirSync(bin, { recursive: true });

    fs.writeFileSync(path.join(dist, "index.html"), "<!doctype html><title>Hubchat</title>\n");
    fs.writeFileSync(path.join(dist, "sw.js"), "// sw\n");

    if (opts.extraFiles > 0) {
      // Sorted after `./index.html` under `tar --sort=name`, pushing the tar listing
      // well past a 64 KiB pipe buffer so early-exit `grep -q` triggers SIGPIPE on tar.
      const padDir = path.join(dist, "z-pad");
      fs.mkdirSync(padDir, { recursive: true });
      for (let i = 0; i < opts.extraFiles; i++) {
        const name = `entry-${String(i).padStart(4, "0")}-padding-for-pipe-buffer-regression.txt`;
        fs.writeFileSync(path.join(padDir, name), "");
      }
    }

    // Fake docker shim: stops package.sh right after the static archive stage with exit 42
    // so the test executes the real package.sh lines 1..44 without needing Docker.
    const dockerShim = path.join(bin, "docker");
    fs.writeFileSync(
      dockerShim,
      "#!/usr/bin/env bash\n" +
        'if [ "${1:-}" = "run" ]; then echo "FAKE_DOCKER_REACHED"; exit 42; fi\n' +
        "exit 0\n",
      { mode: 0o755 },
    );

    if (opts.omitIndexFromTar) {
      // Negative control: wrap `tar` only when creating (`-cf`) to omit index.html from the
      // tarball while keeping `tar -tzf` verbatim, proving package.sh still rejects a missing index.
      const tarShim = path.join(bin, "tar");
      fs.writeFileSync(
        tarShim,
        "#!/usr/bin/env bash\n" +
          'real_tar="$(PATH="${PATH#*:}" command -v tar)"\n' +
          'for a in "$@"; do\n' +
          '  if [ "$a" = "-cf" ]; then exec "$real_tar" --exclude=index.html "$@"; fi\n' +
          "done\n" +
          'exec "$real_tar" "$@"\n',
        { mode: 0o755 },
      );
    }

    const bash = findBash();
    const res = spawnSync(
      bash,
      [
        "-c",
        'PATH="$(cd "$1" && pwd):$PATH" exec bash "$2" ./dist 1.7.4 deadbeef ./out',
        "_",
        bin,
        packageScript,
      ],
      { cwd: tmp, encoding: "utf8", windowsHide: true, timeout: 60_000 },
    );
    const archivePath = path.join(out, "hubchat-web-1.7.4-static.tar.gz");
    const archiveBytes = fs.existsSync(archivePath) ? fs.statSync(archivePath).size : 0;
    return {
      status: res.status,
      signal: res.signal,
      stdout: res.stdout || "",
      stderr: res.stderr || "",
      error: res.error,
      archiveBytes,
    };
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
}

test("package.sh static archive check passes under pipefail on a long archive listing", () => {
  const extraFiles = 2500;
  const r = runPackageStaticStage({ extraFiles });
  const combined = r.stdout + "\n" + r.stderr;
  assert.equal(r.error, undefined, `failed to spawn bash: ${r.error}`);
  assert.doesNotMatch(combined, /has no index\.html/, `unexpected false-negative index failure:\n${combined}`);
  assert.equal(r.status, 42, `expected package.sh to pass static archive check and reach docker shim (exit 42), got ${r.status}:\n${combined}`);
  assert.match(r.stdout, /FAKE_DOCKER_REACHED/);
  assert.match(r.stdout, new RegExp(`hubchat-web-1\\.7\\.4-static\\.tar\\.gz: \\d+ B, ${extraFiles + 2} files`));
  assert.ok(r.archiveBytes > 0, "static tarball was written");
});

test("package.sh static archive check still fails when ./index.html is absent from the tarball", () => {
  const r = runPackageStaticStage({ extraFiles: 20, omitIndexFromTar: true });
  const combined = r.stdout + "\n" + r.stderr;
  assert.equal(r.error, undefined, `failed to spawn bash: ${r.error}`);
  assert.equal(r.status, 1, `expected missing-index tarball to fail with exit 1, got ${r.status}:\n${combined}`);
  assert.doesNotMatch(r.stdout, /FAKE_DOCKER_REACHED/);
  assert.match(combined, /hubchat-web-1\.7\.4-static\.tar\.gz has no index\.html/);
});
