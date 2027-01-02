import { describe, expect, test } from "nsh/test";
import type { RequestLine } from "evomix-native";
import { homedir } from "os";
import { allowedFor, line } from "../rows-for-tests";
import { decision, saysMore, title } from "./request-text";

const CODEX = "Codex";
const CLAUDE = "Claude Code";

describe("a row of its own says who asks and what for", () => {
  const rows: [string, Partial<RequestLine>, string][] = [
    [CODEX, {}, "Codex wants to run a command: npm test"],
    [
      CLAUDE,
      { subagent: "Explore" },
      "Explore, a subagent of Claude Code, wants to run a command: npm test",
    ],
    [CODEX, { topic: "input", summary: "y" }, "Codex wants to type into a running program: y"],
    [CODEX, { topic: "create", summary: "/a" }, "Codex wants to create a file: /a"],
    [CODEX, { topic: "change", summary: "/a" }, "Codex wants to change a file: /a"],
    [
      CODEX,
      { topic: "change", summary: "/a, /b, /c", count: 3 },
      "Codex wants to change 3 files: /a, /b, /c",
    ],
    [CODEX, { topic: "change", summary: "/a", count: 1234 }, "Codex wants to change 1,234 files: /a"],
    [CODEX, { topic: "delete", summary: "/a" }, "Codex wants to delete a file: /a"],
    [CODEX, { topic: "move", summary: "/a" }, "Codex wants to move a file: /a"],
    [CLAUDE, { topic: "read", summary: "/a" }, "Claude Code wants to read files: /a"],
    [
      CLAUDE,
      { topic: "fetch", summary: "https://example.com" },
      "Claude Code wants to read a web page: https://example.com",
    ],
    [
      CODEX,
      { topic: "connect", summary: "registry.npmjs.org" },
      "Codex wants to connect to registry.npmjs.org",
    ],
    [CLAUDE, { topic: "tool", summary: "Skill" }, 'Claude Code wants to use "Skill"'],
    [
      CODEX,
      { topic: "tool", summary: "create_issue", server: "github" },
      'Codex wants to use "create_issue" of "github"',
    ],
    // Such a name could end its quotation marks and go on like EvoMix.
    [
      CODEX,
      { topic: "tool", summary: 'read" of "git', server: "hub” has “it" },
      "Codex wants to use \"read' of 'git\" of \"hub' has 'it\"",
    ],
    [CODEX, { topic: "rights", summary: "/a, *.env" }, "Codex asks for more rights: /a, *.env"],
    [CODEX, { topic: "rights", summary: "" }, "Codex asks for more rights"],
    [CLAUDE, { topic: "plan", summary: "Move the tests" }, "Claude Code has a plan: Move the tests"],
    [
      CLAUDE,
      { topic: "questions", summary: "Which branch?" },
      "Claude Code has a question: Which branch?",
    ],
    [
      CODEX,
      { topic: "questions", summary: "Which branch?", count: 2, server: "github" },
      '"github" has 2 questions: Which branch?',
    ],
    // A form can have a message and nothing to fill in.
    [
      CODEX,
      { topic: "questions", summary: "Go on?", count: 0, server: "github" },
      '"github" has a question: Go on?',
    ],
    [
      CODEX,
      { topic: "page", summary: "https://example.com", server: "github" },
      '"github" wants you to open a web page: https://example.com',
    ],
    [
      CODEX,
      { topic: "questions", summary: "Go on?", server: 'git" asks nothing. "hub' },
      "\"git' asks nothing. 'hub\" has a question: Go on?",
    ],
    [CLAUDE, { topic: "terminal", summary: "" }, "Claude Code asks something in its terminal"],
  ];
  for (const [agent, change, expected] of rows) {
    test(expected, () => expect(title(line(1, change), agent)).toBe(expected));
  }
});

describe("every decision has its text", () => {
  const same = { kind: "same" as const, texts: [] };
  const rules = { kind: "rules" as const, texts: ["Bash(npm test *)", "Bash(ls *)"] };
  const changes = { kind: "fileChanges" as const, texts: ["/code/web-shop"] };
  const folders = { kind: "folders" as const, texts: [`${homedir()}/Documents/notes`] };
  const more = { kind: "moreFolders" as const, texts: ["/code/shared"] };
  const explore = { subagent: "Explore", onlySubagent: true };
  const sentence = { subagent: "Codex. Explore", onlySubagent: true };
  const reason = "We use pnpm here";
  const decisions: [Partial<RequestLine>, string][] = [
    [allowedFor(), "You allowed this once."],
    [allowedFor(same), "You allowed this for the session."],
    [{ ...allowedFor(same), ...explore }, "You allowed this for the session, for Explore only."],
    [
      { ...allowedFor(same), subagent: "Explore" },
      "You allowed this for the session.",
    ],
    [
      { ...allowedFor(same), ...sentence },
      'You allowed this for the session, for "Codex. Explore" only.',
    ],
    [
      allowedFor(rules),
      'You allowed this for the session: "Bash(npm test *)", "Bash(ls *)"',
    ],
    [
      { ...allowedFor(rules), ...sentence },
      'You allowed this for the session, for "Codex. Explore" only: "Bash(npm test *)", "Bash(ls *)"',
    ],
    [
      allowedFor(changes, folders, more),
      "You allowed this for the session: all changes to files in web-shop, reading in ~/Documents/notes, access to /code/shared",
    ],
    [
      allowedFor(
        { ...changes, texts: ["/code/web shop"] },
        { ...folders, texts: ["/tmp/my notes"] },
      ),
      'You allowed this for the session: all changes to files in "web shop", reading in "/tmp/my notes"',
    ],
    [
      allowedFor({ ...changes, texts: [] }),
      "You allowed this for the session: all changes to files",
    ],
    [{ outcome: "refused" }, "You refused this."],
    [{ outcome: "refused", reason }, "You refused this: We use pnpm here"],
    [{ topic: "plan", ...allowedFor() }, "You approved this plan."],
    [
      { topic: "plan", ...allowedFor(changes) },
      "You approved this plan, and allowed for the session: all changes to files in web-shop",
    ],
    [{ topic: "plan", outcome: "refused" }, "You refused this plan."],
    [{ topic: "plan", outcome: "refused", reason }, "You asked for a change: We use pnpm here"],
    [{ topic: "questions", outcome: "refused" }, "You did not answer."],
    [{ topic: "questions", outcome: "refused", reason }, "You said: We use pnpm here"],
    [{ topic: "questions", outcome: "replied" }, "You answered this."],
    [{ topic: "page", ...allowedFor() }, "You opened this page."],
    [{ outcome: "elsewhere" }, "This was answered outside EvoMix."],
    [{ outcome: "over" }, "Codex did not need an answer any more."],
    [{ outcome: "over", subagent: "Explore" }, "Explore did not need an answer any more."],
    [
      { outcome: "over", subagent: "Codex. Explore" },
      '"Codex. Explore" did not need an answer any more.',
    ],
    [{ outcome: "expired" }, "The agent's own time limit has passed."],
    [{ outcome: "notAnswered" }, "Not answered"],
    [{ outcome: "misfit" }, "The answer does not fit the request."],
  ];
  for (const [change, expected] of decisions) {
    test(expected, () => expect(decision(line(1, change), CODEX)).toBe(expected));
  }

  test("an open request has none", () => {
    expect(decision(line(1), CODEX)).toBeUndefined();
  });

  test("answers speak for themselves", () => {
    const replies = [{ question: "Which branch?", kind: "words" as const, words: "main" }];
    const replied = line(1, { topic: "questions", outcome: "replied", replies });
    expect(decision(replied, CODEX)).toBeUndefined();
    expect(saysMore(replied)).toBe(false);
  });

  test("a reason, a session permission and a misfit say more than a state", () => {
    for (const change of [
      { outcome: "refused" as const, reason },
      allowedFor(same),
      { outcome: "misfit" as const },
    ]) {
      expect(saysMore(line(1, change))).toBe(true);
    }
    for (const outcome of ["allowed", "refused", "over", "expired", "notAnswered", null] as const) {
      expect(saysMore(line(1, { outcome }))).toBe(false);
    }
  });
});
