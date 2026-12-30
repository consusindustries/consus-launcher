// The "What's new" list for a release: every note in changes/ that was added
// since the release before it.
//
//   node scripts/release-notes.mjs 1.13.0
//
// Needs the repository's tags and history. Prints nothing when there are no notes.
import { execFileSync } from "node:child_process";

const git = (...args) => execFileSync("git", args, { encoding: "utf8" });
const parts = (v) => v.split(".").map(Number);
const compare = (a, b) => {
  const [x, y] = [parts(a), parts(b)];
  return x[0] - y[0] || x[1] - y[1] || x[2] - y[2];
};

const version = process.argv[2];
if (!/^\d+\.\d+\.\d+$/.test(version ?? "")) {
  console.error("Usage: node scripts/release-notes.mjs <version>");
  process.exit(1);
}

const before = git("tag", "--list", "v*", "--merged", "HEAD")
  .split("\n")
  .map((tag) => tag.slice(1))
  .filter((v) => /^\d+\.\d+\.\d+$/.test(v) && compare(v, version) < 0)
  .sort(compare)
  .at(-1);
if (!before) {
  console.error(`No release before ${version} in this history.`);
  process.exit(1);
}

const added = git("diff", "--no-renames", "--diff-filter=A", "--name-only", `v${before}`, "HEAD", "--", "changes/")
  .split("\n")
  .filter((file) => file.endsWith(".md") && file !== "changes/README.md");
console.error(`${added.length} note(s) since v${before}`);
const notes = added.map((file) => git("show", `HEAD:${file}`).trim()).filter(Boolean);
if (notes.length) console.log(notes.join("\n"));
