// Every dependency is pinned to one exact version, so the code a reviewer
// reads is the code that ships. Fails on a crate without "=x.y.z" in
// src-tauri/Cargo.toml and on an npm range (^, ~, *, >=) in package.json.
import { readFileSync } from "node:fs";

const bad = [];

const pkg = JSON.parse(readFileSync("package.json", "utf8"));
for (const group of ["dependencies", "devDependencies", "optionalDependencies", "peerDependencies"]) {
  for (const [name, version] of Object.entries(pkg[group] ?? {})) {
    if (!/^\d+\.\d+\.\d+(-[\w.]+)?$/.test(version)) bad.push(`package.json ${group}: ${name} "${version}"`);
  }
}

let section = "";
for (const raw of readFileSync("src-tauri/Cargo.toml", "utf8").split("\n")) {
  const line = raw.replace(/#.*$/, "").trim();
  if (line.startsWith("[")) section = line;
  else if (line && /dependencies\]$/.test(section)) {
    const version = line.match(/^[\w-]+\s*=\s*"([^"]*)"/) ?? line.match(/\bversion\s*=\s*"([^"]*)"/);
    if (!version || !/^=\d+\.\d+\.\d+(-[\w.]+)?$/.test(version[1])) bad.push(`src-tauri/Cargo.toml ${section}: ${line}`);
  }
}

if (bad.length) {
  console.error("Not pinned to an exact version:\n  " + bad.join("\n  "));
  process.exit(1);
}
console.log("All dependencies are pinned to exact versions.");
