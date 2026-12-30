import { describe, expect, test } from "nsh/test";
import type { AccessibilityNode, App } from "nsh/test";
import type { AgentReport, NewSession as Started, Problem } from "evomix-native";
import { CODEX, openScreens, problem, session } from "../open-screens";
import type { ScreenOptions } from "../open-screens";

const COMPOSER = "label:What should the agent do?";
const SEND = "role:button[Send]";
const FOLDER = "role:button[/^(Choose a Folder|web-shop|notes)$/]";
const AGENT = "role:button[/^(Choose an Agent|Codex|Claude Code)$/]";
const MODEL = "role:button[/^(Default Model|Large|Small)$/]";
const QUESTION = "role:dialog[/^Do you trust the files in/]";

const CLAUDE: AgentReport = {
  ...CODEX,
  agent: "claudeCode",
  found: "2.1.400",
  needed: "2.1.335",
  path: "/bin/claude",
};
const NOT_TRUSTED = problem("notTrusted", "/private/code/web-shop");

/** The screen after an earlier session with Codex in "web-shop", and with this text. */
function openWith(text: string, options: ScreenOptions = {}) {
  const setup = { session: "n1", folder: "/code/web-shop", agent: "codex", model: null };
  const draft = JSON.stringify({ text, message: "m1", setup });
  return openScreens({ sessions: [], storage: { "draft.new": draft }, ...options });
}

/** Every entry of the open menu, with "*" before the chosen one and "-" before one that is off. */
function entries(app: App) {
  const found: string[] = [];
  const visit = (view: AccessibilityNode) => {
    if (view.role?.startsWith("menuitem")) {
      found.push(`${view.checked === "true" ? "* " : view.disabled ? "- " : ""}${view.name}`);
    }
    view.children.forEach(visit);
  };
  visit(app.accessibility()!);
  return found;
}

describe("a new session", () => {
  test("needs a folder, an agent and a text", async () => {
    const { app } = await openScreens({
      sessions: [],
      answers: { "Host.agents": { agents: [CODEX, CLAUDE], problem: null } },
      modules: { "nsh/desktop": { "FileDialog.openFolder": async () => "/code/web-shop" } },
    });
    const isOff = () => app.accessibility(SEND)?.disabled;

    await app.type(COMPOSER, "Fix it");
    expect(app.texts()).toContain("Choose a folder to start.");
    expect(isOff()).toBe(true);
    await app.press(FOLDER);
    await app.press("role:menuitem[Choose Another Folder…]");
    expect(app.texts()).toContain("Choose an agent to start.");
    expect(isOff()).toBe(true);
    await app.press(AGENT);
    await app.press("role:menuitemradio[Claude Code 2.1.400]");
    expect(app.texts()).toContain("Claude Code works in /code/web-shop with your own sign-in.");
    expect(isOff()).toBe(false);
    await app.clear(COMPOSER);

    expect(isOff()).toBe(true);
  });

  test("cannot start without a folder, also when only one agent is there", async () => {
    const { app } = await openScreens({ sessions: [] });

    await app.type(COMPOSER, "Fix it");

    expect(app.texts()).toContain("Choose a folder to start.");
    expect(app.accessibility(SEND)?.disabled).toBe(true);
  });

  test("shows itself as soon as the list has it", async () => {
    const { app, tell } = await openWith("Fix it");

    await app.press(SEND);
    // The list tells of it a moment later, and until then nothing flickers.
    expect(app.count(COMPOSER)).toBe(1);
    await tell([session({ id: "n1", title: "Fix it", state: "working" })]);

    expect(app.count(COMPOSER)).toBe(0);
    expect(app.accessibility("role:treeitem[/^Fix it/]")?.selected).toBe(true);
  });

  test("does not take a person away from another page", async () => {
    let answer = (_: Problem | null) => {};
    const start = () => new Promise<Problem | null>((resolve) => (answer = resolve));
    const { app, tell } = await openWith("Fix it", { answers: { "Host.start": start } });

    await app.press(SEND);
    await app.press("role:button[Server]");
    answer(null);
    await tell([session({ id: "n1", state: "working" })]);

    expect(app.count("label:Server address")).toBe(1);
  });

  test("has the choices of the one before", async () => {
    const started: Started[] = [];
    const start = async (session: Started) => {
      started.push(session);
      return null;
    };
    const { app, tell } = await openWith("Fix it", { answers: { "Host.start": start } });

    await app.press(SEND);
    await tell([session({ id: "n1" })]);
    await app.press("role:button[New Session]");
    await app.type(COMPOSER, "And that");
    await app.press(SEND);

    expect(started.map(({ folder, agent, text }) => [folder, agent, text])).toEqual([
      ["/code/web-shop", "codex", "Fix it"],
      ["/code/web-shop", "codex", "And that"],
    ]);
    expect(started[1]!.id).not.toBe("n1");
  });
});

describe("the menu of folders", () => {
  test("has the last eight, and one more that was chosen", async () => {
    const sessions = Array.from({ length: 12 }, (_, index) =>
      session({ id: `s${index}`, folder: `/code/f${index >> 1}`, lastMessage: 1_000 - index }),
    );
    sessions.push(session({ id: "a", folder: "/code/a", lastMessage: 5 }));
    sessions.push(session({ id: "b", folder: "/code/b", lastMessage: 4 }));
    sessions.push(session({ id: "c", folder: "/code/c", lastMessage: 3 }));
    const { app } = await openScreens({
      sessions,
      modules: { "nsh/desktop": { "FileDialog.openFolder": async () => "/code/notes" } },
    });
    const last = ["f0", "f1", "f2", "f3", "f4", "f5", "a", "b"].map((name) => `/code/${name}`);

    await app.press(FOLDER);
    expect(entries(app)).toEqual([...last, "Choose Another Folder…"]);
    await app.press("role:menuitem[Choose Another Folder…]");
    await app.press(FOLDER);

    expect(entries(app)).toEqual(["* /code/notes", ...last, "Choose Another Folder…"]);
  });

  test("changes nothing when the dialog is closed", async () => {
    const { app } = await openWith("Fix it", {
      modules: { "nsh/desktop": { "FileDialog.openFolder": async () => null } },
    });

    await app.press(FOLDER);
    await app.press("role:menuitem[Choose Another Folder…]");

    expect(app.count("role:button[web-shop]")).toBe(1);
    expect(app.value(COMPOSER)).toBe("Fix it");
  });
});

describe("the menu of agents", () => {
  test("says which can be used, and why the others cannot", async () => {
    const reports: [Partial<AgentReport>, string][] = [
      [{}, "Codex 0.180.0"],
      [{ status: "missing", found: null, path: null }, "- Codex (not installed)"],
      [
        { status: "tooOld", found: "0.150.0" },
        "- Codex (0.150.0 is too old, 0.160.0 is needed)",
      ],
      [{ status: "noVersion", found: null, reason: "broken" }, "- Codex (does not start)"],
    ];
    for (const [change, entry] of reports) {
      const agents = [{ ...CODEX, ...change }, CLAUDE];
      const { app } = await openScreens({
        sessions: [],
        answers: { "Host.agents": { agents, problem: null } },
      });
      await app.press(AGENT);

      const isOnlyOne = change.status !== undefined;
      expect(entries(app)).toEqual([
        entry,
        `${isOnlyOne ? "* " : ""}Claude Code 2.1.400`,
        "Check Again",
      ]);
    }
  });

  test("a chosen agent that cannot be used any more is not replaced by another one", async () => {
    const agents = [{ ...CODEX, status: "missing" as const }, CLAUDE];
    const { app } = await openWith("Fix it", {
      sessions: [session({ folder: "/code/notes" })],
      answers: { "Host.agents": { agents, problem: null } },
    });

    expect(app.count("role:button[Choose an Agent]")).toBe(1);
    // Another folder is no reason to change the agent.
    await app.press(FOLDER);
    await app.press("role:menuitemradio[/notes$/]");

    expect(app.count("role:button[notes]")).toBe(1);
    expect(app.texts()).toContain("Choose an agent to start.");
    expect(app.accessibility(SEND)?.disabled).toBe(true);
  });

  test("without any agent, the screen says what to install and looks again", async () => {
    let agents: AgentReport[] = [{ ...CODEX, status: "missing" }];
    const { app } = await openWith("Fix it", {
      answers: { "Host.agents": async () => ({ agents, problem: null }) },
    });
    expect(app.texts()).toContain("No agent is ready.");
    expect(app.texts()).toContain(
      "EvoMix works with Codex 0.160.0 or later. Install it, and then check again.",
    );
    expect(app.accessibility(SEND)?.disabled).toBe(true);

    agents = [CODEX];
    await app.press("role:button[Check Again]");

    expect(app.texts()).not.toContain("No agent is ready.");
    expect(app.accessibility(SEND)?.disabled).toBe(false);
  });

  test("several agents that are missing are named together", async () => {
    const agents = [CODEX, CLAUDE].map((report) => ({ ...report, status: "missing" as const }));
    const { app } = await openScreens({
      sessions: [],
      answers: { "Host.agents": { agents, problem: null } },
    });

    expect(app.texts()).toContain(
      "EvoMix works with Codex 0.160.0 or later and Claude Code 2.1.335 or later. " +
        "Install one of them, and then check again.",
    );
  });

  test("an only agent that does not start says why", async () => {
    const broken = { status: "noVersion" as const, found: null, reason: "exit status: 1" };
    const agents = [{ ...CODEX, ...broken }];
    const { app } = await openScreens({
      sessions: [],
      answers: { "Host.agents": { agents, problem: null } },
    });

    expect(app.texts()).toContain("Codex does not start.");
    expect(app.texts()).toContain("/bin/codex\nexit status: 1");
  });

  test("a shell that cannot be read says why and can be read again", async () => {
    const reason = "it did not answer within 10 seconds";
    let found: Problem | null = problem("environment", "/bin/zsh", reason);
    const look = async () => ({ agents: found ? [] : [CODEX], problem: found });
    const { app } = await openWith("Fix it", { answers: { "Host.agents": look } });
    const title = "EvoMix cannot read the settings of your shell, so it cannot find your agents.";
    expect(app.texts()).toContain(title);
    expect(app.texts()).toContain("it did not answer within 10 seconds");
    expect(app.accessibility(SEND)?.disabled).toBe(true);

    found = null;
    await app.press("role:button[Check Again]");

    expect(app.texts()).not.toContain(title);
    expect(app.accessibility(SEND)?.disabled).toBe(false);
  });

  test("looking for them does not hold up a person who has chosen before", async () => {
    const { app } = await openWith("Fix it", {
      answers: { "Host.agents": () => new Promise(() => {}) },
    });

    expect(app.accessibility(SEND)?.disabled).toBe(false);
    await app.press(AGENT);
    expect(entries(app)).toEqual(["- Looking for agents…", "Check Again"]);
  });
});

describe("the menu of models", () => {
  const LARGE = { id: "gpt-large", name: "Large" };
  const SMALL = { id: "gpt-small", name: "Small" };

  test("loads them when it opens", async () => {
    let answer = (_: unknown) => {};
    const models = () => new Promise((resolve) => (answer = resolve));
    const { app } = await openWith("", { answers: { "Host.models": models } });

    await app.press(MODEL);
    expect(entries(app)).toEqual(["* Default Model", "- Loading models…"]);
    answer({ models: [LARGE, SMALL], problem: null });
    await app.waitUntil(() => entries(app).length === 3);

    expect(entries(app)).toEqual(["* Default Model", "Large", "Small"]);
  });

  test("the chosen one is started, and another agent brings back the default", async () => {
    const started: (string | null)[] = [];
    const { app } = await openWith("Fix it", {
      answers: {
        "Host.agents": { agents: [CODEX, CLAUDE], problem: null },
        "Host.models": { models: [LARGE, SMALL], problem: null },
        "Host.start": async ({ model }: Started) => {
          started.push(model);
          return problem("database", null, "disk is full");
        },
      },
    });

    await app.press(MODEL);
    await app.press("role:menuitemradio[Small]");
    expect(app.count("role:button[Small]")).toBe(1);
    await app.press(SEND);
    await app.press(AGENT);
    await app.press("role:menuitemradio[Codex 0.180.0]");
    expect(app.count("role:button[Small]")).toBe(1);
    await app.press(AGENT);
    await app.press("role:menuitemradio[Claude Code 2.1.400]");
    expect(app.count("role:button[Default Model]")).toBe(1);
    await app.press(SEND);

    expect(started).toEqual(["gpt-small", null]);
  });

  test("that cannot be loaded are asked for again when it opens", async () => {
    let answer: unknown = { models: [], problem: problem("models", null, "no answer") };
    const { app } = await openWith("Fix it", {
      answers: { "Host.models": async () => answer },
    });

    await app.press(MODEL);
    expect(entries(app)).toEqual(["* Default Model", "- The models could not be loaded"]);
    await app.press("role:menuitemradio[Default Model]");
    expect(app.accessibility(SEND)?.disabled).toBe(false);
    answer = { models: [LARGE], problem: null };
    await app.press(MODEL);

    expect(entries(app)).toEqual(["* Default Model", "Large"]);
  });
});

describe("a session that the host refuses", () => {
  const cases: [Partial<Problem>, string[]][] = [
    [
      { code: "database", reason: "disk is full" },
      ["EvoMix could not save your message, so the agent did not get it.", "disk is full"],
    ],
    [
      { code: "folder", path: "/code/web-shop", reason: "No such file or directory" },
      ['EvoMix cannot open "web-shop".', "No such file or directory"],
    ],
    [
      { code: "folder", path: "/code/web-shop", reason: null },
      [
        'EvoMix cannot open "web-shop".',
        "Allow EvoMix to use it in System Settings > Privacy & Security > Files and Folders.",
      ],
    ],
    [
      { code: "reused", reason: "another session has this identifier" },
      ["EvoMix could not send this message.", "another session has this identifier"],
    ],
    [{ code: "tooLong" }, ["This message is too long for Codex."]],
  ];
  for (const [change, texts] of cases) {
    test(`says why: ${change.code}, ${change.reason}`, async () => {
      const refusal = { path: null, reason: null, repository: null, ...change };
      const { app } = await openWith("Fix it", { answers: { "Host.start": async () => refusal } });

      await app.press(SEND);

      for (const text of texts) expect(app.texts()).toContain(text);
      expect(app.value(COMPOSER)).toBe("Fix it");
    });
  }

  test("names the agent of the message, also when it cannot be used any more", async () => {
    let refuse = (_: Problem) => {};
    let agents: AgentReport[] = [CODEX];
    const { app } = await openWith("Fix it", {
      answers: {
        "Host.agents": async () => ({ agents, problem: null }),
        "Host.start": () => new Promise<Problem>((resolve) => (refuse = resolve)),
      },
    });

    await app.press(SEND);
    agents = [{ ...CODEX, status: "missing" }];
    await app.press(AGENT);
    await app.press("role:menuitem[Check Again]");
    refuse(problem("tooLong", null));
    await app.waitUntil(() => app.count("text:/^This message is too long/") === 1);

    expect(app.texts()).toContain("This message is too long for Codex.");
  });

  test("says nothing more after the next attempt or another choice", async () => {
    let refusal: Problem | null = problem("tooLong", null);
    const { app } = await openWith("Fix it", { answers: { "Host.start": async () => refusal } });
    const notice = "text:This message is too long for Codex.";

    await app.press(SEND);
    expect(app.count(notice)).toBe(1);
    await app.press(MODEL);
    await app.press("role:menuitemradio[Default Model]");
    expect(app.count(notice)).toBe(0);
    await app.press(SEND);
    expect(app.count(notice)).toBe(1);
    refusal = null;
    await app.press(SEND);

    expect(app.count(notice)).toBe(0);
  });
});

describe("a folder that nobody has been asked about", () => {
  /** A host that needs a yes first. */
  function strictHost(asked: Problem = NOT_TRUSTED) {
    const calls: string[] = [];
    let isTrusted = false;
    return {
      calls,
      answers: {
        "Host.start": async ({ id, message }: Started) => {
          calls.push(`start ${id} ${message}`);
          return isTrusted ? null : asked;
        },
        "Host.trust": async (folder: string) => {
          calls.push(`trust ${folder}`);
          isTrusted = true;
          return null;
        },
      },
    };
  }

  test("starts after a yes, with the same identifiers", async () => {
    const { calls, answers } = strictHost();
    const { app } = await openWith("Fix it", { answers });

    await app.press(SEND);
    expect(app.count('role:dialog[Do you trust the files in "web-shop"?]')).toBe(1);
    expect(app.texts()).toContain("/private/code/web-shop");
    await app.press("role:button[Trust and Start]");

    expect(app.count(QUESTION)).toBe(0);
    expect(calls).toEqual(["start n1 m1", "trust /private/code/web-shop", "start n1 m1"]);
    expect(app.value(COMPOSER)).toBe("");
  });

  test("a second Return says no, and the text comes back without a complaint", async () => {
    const { calls, answers } = strictHost();
    const { app } = await openWith("Fix it", { answers });
    const before = app.texts();

    await app.press(COMPOSER);
    await app.keyboard.press("Enter");
    expect(app.count(QUESTION)).toBe(1);
    await app.keyboard.press("Enter");

    expect(app.count(QUESTION)).toBe(0);
    expect(calls).toEqual(["start n1 m1"]);
    expect(app.value(COMPOSER)).toBe("Fix it");
    expect(app.texts()).toEqual(before);
  });

  test("Escape says no", async () => {
    const { calls, answers } = strictHost();
    const { app } = await openWith("Fix it", { answers });

    await app.press(SEND);
    await app.keyboard.press("Escape");

    expect(app.count(QUESTION)).toBe(0);
    expect(calls).toEqual(["start n1 m1"]);
    expect(app.value(COMPOSER)).toBe("Fix it");
  });

  test("a yes that cannot be kept says why", async () => {
    const { answers } = strictHost();
    const full = problem("database", null, "disk is full");
    const { app } = await openWith("Fix it", {
      answers: { ...answers, "Host.trust": async () => full },
    });

    await app.press(SEND);
    await app.press("role:button[Trust and Start]");

    expect(app.texts()).toContain("disk is full");
    expect(app.value(COMPOSER)).toBe("Fix it");
  });

  test("names the repository as soon as EvoMix works with Claude Code", async () => {
    const asked = { ...NOT_TRUSTED, repository: "/private/code/shop" };
    const line =
      "Claude Code applies your answer to the whole Git repository: /private/code/shop";
    // A person can install it later, and the answer counts then.
    for (const agents of [[CODEX], [CODEX, { ...CLAUDE, status: "missing" as const }]]) {
      const { answers } = strictHost(asked);
      const { app } = await openWith("Fix it", {
        answers: { ...answers, "Host.agents": { agents, problem: null } },
      });
      await app.press(SEND);

      expect(app.texts().includes(line)).toBe(agents.length === 2);
    }
  });
});
