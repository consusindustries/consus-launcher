// The launcher's version. The repository carries 0.0.0; the release workflow
// writes the real one in before it compiles, so no pull request ever bumps it.
//
//   node scripts/version.mjs set 1.13.0   write a version everywhere it appears
//   node scripts/version.mjs check        fail unless every place agrees, and print it
//   node scripts/version.mjs next         the version after the newest v* tag on origin
//   node scripts/version.mjs next 1.12.1  the same, but this one, if it is free and newer
//
// To build a release from source: check out its tag, then `set` its version.
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";

const SEMVER = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/;

// One pattern per place. Group 2 is the version; exactly one match is allowed.
const PLACES = [
  ["package.json", /^(  "version": ")([^"]+)(",)$/gm],
  ["package-lock.json", /^(  "version": ")([^"]+)(",)$/gm],
  ["package-lock.json", /^(    "": \{\n      "name": "consus-launcher",\n      "version": ")([^"]+)(",)$/gm],
  ["src-tauri/tauri.conf.json", /^(  "version": ")([^"]+)(",)$/gm],
  ["src-tauri/Cargo.toml", /^(\[package\]\nname = "consus-launcher"\nversion = ")([^"]+)(")$/gm],
  ["src-tauri/Cargo.lock", /^(name = "consus-launcher"\nversion = ")([^"]+)(")$/gm],
  ["policy/launcher-policy.json", /^(  "launcher": ")([^"]+)(",)$/gm],
];

function fail(message) {
  console.error(message);
  process.exit(1);
}

// Git on Windows may check files out with CRLF; match on LF, write back as found.
function read(file) {
  const raw = readFileSync(file, "utf8");
  return { text: raw.replaceAll("\r\n", "\n"), crlf: raw.includes("\r\n") };
}

function find(file, pattern) {
  const found = [...read(file).text.matchAll(pattern)];
  if (found.length !== 1) fail(`${file}: expected one version to match ${pattern}, found ${found.length}`);
  return found[0][2];
}

function check() {
  const seen = PLACES.map(([file, pattern]) => [file, find(file, pattern)]);
  if (new Set(seen.map(([, v]) => v)).size !== 1) {
    fail("Versions differ:\n" + seen.map(([file, v]) => `  ${file} ${v}`).join("\n"));
  }
  return seen[0][1];
}

function set(version) {
  if (!SEMVER.test(version ?? "")) fail(`Not a version like 1.13.0: ${version}`);
  for (const [file, pattern] of PLACES) {
    find(file, pattern);
    const { text, crlf } = read(file);
    const next = text.replace(pattern, (_, before, _old, after) => before + version + after);
    writeFileSync(file, crlf ? next.replaceAll("\n", "\r\n") : next);
  }
  return check();
}

const parts = (v) => v.split(".").map(Number);
const compare = (a, b) => {
  const [x, y] = [parts(a), parts(b)];
  return x[0] - y[0] || x[1] - y[1] || x[2] - y[2];
};

function next(wanted) {
  const tags = execFileSync("git", ["ls-remote", "--tags", "--refs", "origin", "v*"], { encoding: "utf8" });
  const released = tags
    .split("\n")
    .map((line) => line.split("refs/tags/v")[1])
    .filter((v) => v && SEMVER.test(v))
    .sort(compare);
  const newest = released.at(-1);
  if (!newest) fail("No v* tag on origin to count from.");
  if (!wanted) return `${parts(newest)[0]}.${parts(newest)[1] + 1}.0`;
  if (!SEMVER.test(wanted)) fail(`Not a version like 1.13.0: ${wanted}`);
  if (compare(wanted, newest) <= 0) fail(`${wanted} is not newer than the last release, ${newest}.`);
  return wanted;
}

const [command, version] = process.argv.slice(2);
if (command === "set") console.log(set(version));
else if (command === "check") console.log(check());
else if (command === "next") console.log(next(version));
else fail("Usage: node scripts/version.mjs set <version> | check | next [version]");
