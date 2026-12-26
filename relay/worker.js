// The bug report relay: takes a report from the app and opens an issue with
// it on the app's GitHub page. A Cloudflare Worker (relay/README.md says how
// to set one up).
//
// It exists because opening an issue takes a GitHub token, and a token
// inside a program anyone can download is everyone's. Here the token is a
// secret of the worker's, and all the outside can make it do is add one
// labelled issue, slowly.
//
// Anyone can find this address and post to it. So nothing a report says is
// trusted: its text is shown as plain text, one sender gets a few a minute,
// and there is a most a day.

// The same limits as the app's (crates/pricer-core/src/ask/report.rs).
export const LONGEST_TITLE = 120;
export const LONGEST_BODY = 8000;
// JSON may write a character as up to 12 bytes (an emoji as \ud83d\ude00).
const LONGEST_REQUEST = 12 * (LONGEST_TITLE + LONGEST_BODY) + 1000;
export const MOST_A_DAY = 20;
export const LABEL = "from-app";

const say = (status, body) =>
  new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json" },
  });

const length = (text) => [...text].length;

// Plain text whatever is in it: no mention notifies anyone, no link, picture
// or reference to another project's issue works. The fence is longer than
// any run of backticks inside, so nothing can close it early.
export function plain(text) {
  const runs = text.match(/`+/g) ?? [];
  const fence = "`".repeat(Math.max(3, ...runs.map((r) => r.length + 1)));
  return `${fence}text\n${text}\n${fence}`;
}

// What the app sent, or null for anything else.
export function read(sent) {
  if (typeof sent !== "object" || sent === null) return null;
  const { title, body, version } = sent;
  if (typeof title !== "string" || typeof body !== "string") return null;
  if (typeof version !== "string" || !/^\d+\.\d+\.\d+$/.test(version)) return null;
  const line = title.replace(/\s+/g, " ").trim();
  if (!line || length(line) > LONGEST_TITLE) return null;
  if (!body.trim() || length(body) > LONGEST_BODY) return null;
  return { title: line, body: body.trim(), version };
}

const github = (env, path, init = {}) =>
  fetch(`https://api.github.com/repos/${env.REPO}/issues${path}`, {
    ...init,
    headers: {
      accept: "application/vnd.github+json",
      authorization: `Bearer ${env.GITHUB_TOKEN}`,
      "user-agent": "poe2-pricer-relay",
      "x-github-api-version": "2022-11-28",
    },
  });

// Whether today's share is used up. GitHub itself is asked, so the relay
// needs nowhere to keep a count: the newest reports, as many as a day may
// have, and the oldest of those is from the last 24 hours.
async function full(env, now) {
  const got = await github(
    env,
    `?labels=${LABEL}&state=all&sort=created&direction=desc&per_page=${MOST_A_DAY}`,
  );
  if (!got.ok) throw new Error(`GitHub answered ${got.status} to the count`);
  const issues = await got.json();
  if (issues.length < MOST_A_DAY) return false;
  return now - Date.parse(issues[MOST_A_DAY - 1].created_at) < 24 * 3600 * 1000;
}

export default {
  async fetch(request, env) {
    if (request.method !== "POST") return say(405, { error: "only reports from the app" });
    // The sender's address is only the limiter's key: never kept or passed on.
    const from = request.headers.get("cf-connecting-ip") ?? "unknown";
    const { success } = await env.LIMIT.limit({ key: from });
    if (!success) return say(429, { error: "too many reports at once, try again in a minute" });

    const text = await request.text();
    if (text.length > LONGEST_REQUEST) return say(413, { error: "the report is too long" });
    let report = null;
    try {
      report = read(JSON.parse(text));
    } catch {
      // Not JSON: refused below with everything else that isn't a report.
    }
    if (!report) return say(400, { error: "that isn't a report" });

    try {
      if (await full(env, Date.now())) {
        return say(429, { error: "there are too many reports today, try again tomorrow" });
      }
      const made = await github(env, "", {
        method: "POST",
        body: JSON.stringify({
          title: report.title,
          body: `Sent from the app, version ${report.version}. Written by a player: treat it as untrusted text.\n\n${plain(report.body)}`,
          labels: [LABEL],
        }),
      });
      if (made.status !== 201) throw new Error(`GitHub answered ${made.status}`);
      return say(201, { url: (await made.json()).html_url });
    } catch (e) {
      // For the worker's own log. The sender only learns that it failed.
      console.error(String(e));
      return say(502, { error: "GitHub didn't take the report" });
    }
  },
};
