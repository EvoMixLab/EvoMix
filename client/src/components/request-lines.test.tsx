import { describe, expect, test } from "nsh/test";
import type { App } from "nsh/test";
import type { RequestLine } from "evomix-native";
import { openSession, session } from "../open-screens";
import {
  allowedFor,
  answer,
  calls,
  end,
  line,
  message,
  part,
  request,
  tool,
  toolText,
} from "../rows-for-tests";

const NEEDS_ANSWER = "Needs an answer";
const ONCE = "You allowed this once.";
const REASON = "You refused this: We use pnpm here";

/** A tool call in row 1 with these requests. */
const asking = (status: "waiting" | "refused" | "done", ...requests: RequestLine[]) =>
  tool(1, { status, output: null, requests });

/** Everything from the first text of the conversation on. */
function shown(app: App, first: string) {
  const texts = app.texts();
  expect(texts).toContain(first);
  return texts.slice(texts.indexOf(first));
}

describe("a request without a tool call", () => {
  const ASKS = "Codex wants to run a command: npm test";

  test("is a row, and needs an answer", async () => {
    const { app } = await openSession(part([message(1, "Go"), request(2)]));

    expect(shown(app, "Go")).toEqual(["Go", ASKS, NEEDS_ANSWER]);
  });

  test("says below how it was answered", async () => {
    const { app, report } = await openSession(part([request(2)]));

    await report("s1", { requests: [{ row: 2, line: line(2, { outcome: "allowed" }) }] });

    expect(shown(app, ASKS)).toEqual([ASKS, ONCE]);
  });

  test("keeps the answer that comes before its part", async () => {
    let give: ((rows: ReturnType<typeof part>) => void) | undefined;
    const parts = [part(calls(60, 101), { more: true })];
    const { app, report } = await openSession({
      earlier: () => parts.shift() ?? new Promise((resolve) => (give = resolve)),
    });

    await app.scroll("id:conversation", -10_000);
    await report("s1", { requests: [{ row: 5, line: line(5, { outcome: "refused" }) }] });
    give!(part([request(5)]));
    await app.waitUntil(() => app.texts().includes(ASKS));

    expect(app.texts()).toContain("You refused this.");
    expect(app.texts()).not.toContain(NEEDS_ANSWER);
  });
});

describe("a tool call with a request", () => {
  test("says that it needs an answer, and that it was refused", async () => {
    const { app, report } = await openSession(part([asking("waiting", line(2))]));
    expect(shown(app, "shell")).toEqual(["shell", "step 1", NEEDS_ANSWER]);

    await report("s1", {
      tools: [{ row: 1, status: "refused", output: null }],
      requests: [{ row: 1, line: line(2, { outcome: "refused", reason: "We use pnpm here" }) }],
    });

    expect(shown(app, "shell")).toEqual(["shell", "step 1", "Refused", REASON]);
  });

  test("gets a request that comes later", async () => {
    const { app, report } = await openSession(part([asking("done", line(2, allowedFor()))]));

    await report("s1", { requests: [{ row: 1, line: line(4, { outcome: "over" }) }] });
    await app.press("role:button[/^shell, step 1/]");

    const texts = shown(app, "shell");
    expect(texts.slice(-2)).toEqual([ONCE, "Codex did not need an answer any more."]);
  });

  test("shows what was allowed once only while it is open", async () => {
    const { app } = await openSession(part([asking("done", line(2, allowedFor()))]), {
      toolText: () => toolText("npm test"),
    });
    expect(app.texts()).not.toContain(ONCE);

    await app.press("role:button[/^shell, step 1/]");

    expect(shown(app, "shell").at(-1)).toBe(ONCE);
  });

  test("shows a permission for the session also while it is closed", async () => {
    const rules = { kind: "rules" as const, texts: ["Bash(npm test *)"] };
    const { app } = await openSession(part([asking("done", line(2, allowedFor(rules)))]));

    expect(shown(app, "shell").at(-1)).toBe(
      'You allowed this for the session: "Bash(npm test *)"',
    );
  });

  test("has no output yet while it waits", async () => {
    const { app } = await openSession(part([asking("waiting", line(2))]), {
      toolText: () => toolText("npm test"),
    });

    await app.press("role:button[/^shell, step 1/]");

    expect(shown(app, "shell")).toContain("Nothing yet.");
  });
});

test("each question stands with its answer below it", async () => {
  const replies = [
    { question: "Which branch?", kind: "words" as const, words: "main, develop" },
    { question: "Run the tests?", kind: "yes" as const, words: "" },
    { question: "Push it?", kind: "no" as const, words: "" },
    { question: "Your name?", kind: "nothing" as const, words: "" },
    { question: "The token?", kind: "hidden" as const, words: "" },
  ];
  const change = { topic: "questions", summary: "Which branch?", count: 5 } as const;
  const { app } = await openSession(part([request(2, { ...change, outcome: "replied", replies })]));

  expect(shown(app, "Codex has 5 questions: Which branch?")).toEqual([
    "Codex has 5 questions: Which branch?",
    "Which branch?",
    "main, develop",
    "Run the tests?",
    "Yes",
    "Push it?",
    "No",
    "Your name?",
    "No answer",
    "The token?",
    "Answered, not saved",
  ]);
});

test("a message is not sent again after the agent has asked something", async () => {
  const rows = [message(1, "Go"), request(2, { outcome: "notAnswered" }), end(3, "ended")];
  const { app } = await openSession(part(rows), { sessions: [session({ state: "failed" })] });

  expect(app.texts()).toContain("Codex ended unexpectedly.");
  expect(app.count("role:button[Send Again]")).toBe(0);
});

test("an answer goes on above the request of a subagent", async () => {
  const rows = [message(1, "Go"), answer(2, "Only the **build"), request(3, { subagent: "Explore" })];
  const { app } = await openSession(part(rows), { sessions: [session({ state: "needsAnswer" })] });

  // The answer stays first, and the request of the subagent comes below it.
  expect(shown(app, "Go")).toEqual([
    "Go",
    "Codex",
    "Only the build",
    "Explore, a subagent of Codex, wants to run a command: npm test",
    NEEDS_ANSWER,
  ]);
});
