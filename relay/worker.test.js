// `npm test` in relay/: the relay against a stand-in GitHub, no network.
import assert from "node:assert/strict";
import { afterEach, test } from "node:test";
import relay, { LONGEST_BODY, MOST_A_DAY, plain } from "./worker.js";

const realFetch = globalThis.fetch;
afterEach(() => {
  globalThis.fetch = realFetch;
});

const TOKEN = "not-a-real-token";
const PAGE = "https://github.com/someone/app/issues/7";
const REPORT = { title: "A  price\nis wrong", body: "It said 1 div.", version: "0.1.262" };

// GitHub with `before` reports, the last made `hours` ago each.
function github({ before = 0, hours = 1, status = 201 } = {}) {
  const calls = [];
  globalThis.fetch = async (url, init) => {
    calls.push({ url, ...init });
    if (init.method === "POST") {
      return new Response(JSON.stringify({ html_url: PAGE, message: TOKEN }), { status });
    }
    const at = new Date(Date.now() - hours * 3600 * 1000).toISOString();
    return new Response(JSON.stringify(Array(before).fill({ created_at: at })));
  };
  return calls;
}

async function send(body, { method = "POST", allowed = true } = {}) {
  const env = {
    REPO: "someone/app",
    GITHUB_TOKEN: TOKEN,
    LIMIT: { limit: async () => ({ success: allowed }) },
  };
  const init = method === "POST" ? { method, body: typeof body === "string" ? body : JSON.stringify(body) } : { method };
  const got = await relay.fetch(new Request("https://relay.example/", init), env);
  const text = await got.text();
  assert.ok(!text.includes(TOKEN), "the token never comes back");
  return { status: got.status, ...JSON.parse(text) };
}

test("a report becomes one labelled issue", async () => {
  const calls = github();
  assert.deepEqual(await send(REPORT), { status: 201, url: PAGE });
  assert.equal(calls.length, 2);
  assert.equal(calls[1].url, "https://api.github.com/repos/someone/app/issues");
  assert.equal(calls[1].headers.authorization, `Bearer ${TOKEN}`);
  const issue = JSON.parse(calls[1].body);
  assert.equal(issue.title, "A price is wrong");
  assert.deepEqual(issue.labels, ["from-app"]);
  assert.ok(issue.body.includes("version 0.1.262") && issue.body.includes("It said 1 div."));
});

test("anything that isn't a report never reaches GitHub", async () => {
  const calls = github();
  for (const bad of [
    "not json",
    "null",
    "[]",
    {},
    { ...REPORT, title: " " },
    { ...REPORT, title: "x".repeat(121) },
    { ...REPORT, body: 3 },
    { ...REPORT, body: "x".repeat(LONGEST_BODY + 1) },
    { ...REPORT, version: "1; @everyone" },
  ]) {
    assert.equal((await send(bad)).status, 400, JSON.stringify(bad).slice(0, 60));
  }
  assert.equal((await send("x".repeat(200_000))).status, 413);
  assert.equal((await send(null, { method: "GET" })).status, 405);
  assert.equal((await send(REPORT, { allowed: false })).status, 429);
  assert.equal(calls.length, 0);
});

test("the longest report the app sends is taken, emoji and all", async () => {
  github();
  assert.equal((await send({ ...REPORT, body: "😀".repeat(LONGEST_BODY) })).status, 201);
});

test("there is a most a day", async () => {
  let calls = github({ before: MOST_A_DAY });
  assert.equal((await send(REPORT)).status, 429);
  assert.equal(calls.length, 1);
  calls = github({ before: MOST_A_DAY, hours: 25 });
  assert.equal((await send(REPORT)).status, 201);
  github({ before: MOST_A_DAY - 1 });
  assert.equal((await send(REPORT)).status, 201);
});

test("GitHub's refusal is said without its words", async () => {
  github({ status: 401 });
  assert.deepEqual(await send(REPORT), { status: 502, error: "GitHub didn't take the report" });
});

test("a report can't get out of its box", () => {
  assert.equal(plain("a ```` @someone"), "`````text\na ```` @someone\n`````");
  assert.equal(plain("hi"), "```text\nhi\n```");
});
