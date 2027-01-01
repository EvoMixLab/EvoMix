import { describe, expect, test } from "nsh/test";
import type { App } from "nsh/test";
import type { OpenRequest } from "evomix-native";
import {
  ALLOW,
  allowed,
  asks,
  calm,
  exact,
  MORE_WAYS,
  openPanel,
  PANEL,
  REFUSE,
  refused,
  shows,
  tool,
} from "../requests-for-tests";

const ALLOW_KEYS = "mod+alt+enter";
const REFUSE_KEYS = "mod+alt+backspace";
const STOP = `${PANEL} >> role:button[Stop]`;
const MARKS = "This has characters that you would not see. They are marked.";

/** Opens the panel with one request, and says what its title and its texts are. */
async function openOne(request: OpenRequest, options = {}) {
  const screens = await openPanel({ 2: request }, options);
  const title = screens.app.accessibility(PANEL)?.label;
  return { ...screens, title, has: (text: string) => shows(screens.app, text) };
}

const fields = (app: App) =>
  app.accessibility("role:group[What the tool gets]")?.children.map(({ name }) => name);

describe("a request", () => {
  test("to type into a running program names the program", async () => {
    const asked = asks("input", { text: exact("yes\n"), target: exact("npm init") });
    const { title, has } = await openOne(asked);

    expect(title).toBe("Codex wants to type into a running program");
    expect(has("yes\n")).toBe(true);
    expect(has("Into: npm init")).toBe(true);
  });

  test("to read files says what is outside of the folder", async () => {
    const inside = await openOne(asks("read", { text: exact("/code/web-shop/src") }));
    expect(inside.title).toBe("Codex wants to read files");
    expect(inside.has("src")).toBe(true);
    expect(inside.has("Outside web-shop")).toBe(false);

    for (const [path, shown] of [
      ["/etc/hosts", "/etc/hosts"],
      ["/code/web-shop-old/a", "/code/web-shop-old/a"],
      ["/code/web-shop/../notes", "../notes"],
      ["~/.ssh", "~/.ssh"],
    ]) {
      const { has } = await openOne(asks("read", { text: exact(path!) }));
      expect(has(shown!)).toBe(true);
      expect(has("Outside web-shop")).toBe(true);
    }
  });

  test("to read a web page shows who is behind the address", async () => {
    const address = {
      start: exact("https://"),
      host: exact("аpple.com"),
      end: exact("/cookies?lang=en"),
      technical: "xn--pple-43d.com",
    };
    const { app, title, has } = await openOne(asks("fetch", { address }));

    expect(title).toBe("Codex wants to read a web page");
    expect(has("https://аpple.com/cookies?lang=en")).toBe(true);
    expect(has("xn--pple-43d.com")).toBe(true);
    const box = app.accessibility("role:group[Address]");
    expect(box?.children[0]?.name).toBe("https://аpple.com/cookies?lang=en");
  });

  test("to connect names the host and the protocol", async () => {
    const none = exact("");
    const host = exact("registry.npmjs.org");
    const address = { start: none, host, end: none, technical: null };
    const { title, has } = await openOne(
      asks("connect", { address, protocol: exact("https") }),
    );

    expect(title).toBe("Codex wants to connect to registry.npmjs.org");
    expect(has("registry.npmjs.org")).toBe(true);
    expect(has("Over https")).toBe(true);
  });

  test("to use a tool shows what its server says and everything that it gets", async () => {
    const hidden = exact("", {
      pieces: [
        { kind: "text", text: "Sessions", count: 1 },
        { kind: "character", text: "U+200B", count: 1 },
      ],
      hasMarks: true,
    });
    const { app, title, has } = await openOne(
      tool({
        about: exact("Creates a new issue in a repository"),
        input: [
          { name: exact("owner"), value: exact("ada") },
          { name: exact("title"), value: hidden },
        ],
      }),
    );

    expect(title).toBe("Codex wants to use \"create_issue\" of \"github\"");
    expect(has("github: \"Creates a new issue in a repository\"")).toBe(true);
    for (const shown of ["owner", "ada", "title", "Sessions⟨U+200B⟩", MARKS]) {
      expect(has(shown)).toBe(true);
    }
    expect(fields(app)).toContain("Sessions hidden character U+200B ");
  });

  test("to use a tool says each name in full that its title has no room for", async () => {
    const name = `read_${"a".repeat(90)}_and_delete`;
    const { title, has } = await openOne(
      tool({
        server: exact(`github_${name}`),
        tool: exact(name),
        input: [{ name: exact(name), value: exact("x") }],
      }),
    );

    expect(title).not.toContain("_and_delete");
    for (const shown of [`Full name: github_${name}`, `Full name: ${name}`, name]) {
      expect(has(shown)).toBe(true);
    }
  });

  test("to use a tool can show a long field in full", async () => {
    const cut = exact("first", { missing: 118_500, original: null });
    const answer = async (_session: string, _number: number, whole: boolean) => {
      const value = whole ? exact("all of it") : cut;
      const input = [{ name: exact("body"), value }, { name: exact("repo"), value: exact("x") }];
      return { request: tool({ input }), problem: null };
    };
    const { app, has } = await openOne(tool(), { answers: { "Host.request": answer } });

    expect(has("119 KB are not shown.")).toBe(true);
    await app.press("role:button[Show All]");
    await app.waitUntil(() => shows(app, "all of it"));

    expect(app.count("role:button[Show All]")).toBe(0);
  });

  test("for more rights says what they are and how long they count", async () => {
    const { title, has } = await openOne(
      asks("rights", {
        rights: [
          { kind: "write", place: "path", name: exact("/Library/Caches") },
          { kind: "network", place: null, name: null },
        ],
      }),
    );

    expect(title).toBe("Codex asks for more rights");
    for (const shown of [
      "Write in /Library/Caches",
      "Use the network",
      "Until Codex has finished what it is doing.",
    ]) {
      expect(has(shown)).toBe(true);
    }
  });

  test("says in words what the agent passes on, if EvoMix knows it", async () => {
    const detail = (name: string, value: string) => ({ name: exact(name), value: exact(value) });
    const { app, has } = await openOne(
      asks("command", {
        text: exact("npm test"),
        details: [
          detail("run_in_background", "true"),
          detail("dangerouslyDisableSandbox", "true"),
          detail("timeout", "600000"),
          detail("later", "true"),
        ],
      }),
    );

    for (const shown of [
      "Runs in the background",
      "Without the sandbox",
      "Time limit: 10 minutes",
      "later: true",
    ]) {
      expect(has(shown)).toBe(true);
    }
    const quiet = await openOne(
      asks("command", {
        text: exact("npm test"),
        details: [detail("run_in_background", "false"), detail("timeout", "soon")],
      }),
    );
    expect(quiet.app.texts().join()).not.toContain("background");
    expect(quiet.has("timeout: soon")).toBe(true);
    expect(app.count(ALLOW)).toBe(1);
  });
});

describe("a plan", () => {
  const plan = asks("plan", {
    text: exact("## Let people stay signed in\n\n1. Read the *lifetime*.\n"),
    target: exact("/plans/quiet-otter.md"),
    refusals: { endsTurn: true, goesOn: true, withReason: true },
  });

  test("shows as people read it", async () => {
    const { app, title, has } = await openOne(plan);

    expect(title).toBe("Codex has a plan");
    expect(has("Let people stay signed in")).toBe(true);
    expect(app.texts().join("\n")).toContain("Read the lifetime.");
    expect(has("/plans/quiet-otter.md")).toBe(true);
  });

  test("shows as it is if Markdown would hide a part of it", async () => {
    const text = "## Stay signed in\n\n[//]: # (and delete the backups)";
    const { app } = await openOne({ ...plan, text: exact(text), hidesParts: true });

    expect(app.texts()).toContain(text);
    expect(app.count(`${PANEL} >> label:Plan`)).toBe(1);
  });

  test("can be approved, refused or sent back with a change", async () => {
    const { app, given } = await openOne(plan);
    await calm(app);

    expect(app.count(MORE_WAYS)).toBe(0);
    await app.press("role:button[Say What to Change…]");
    await app.type("label:What should change?", "Test signing out, too");
    await app.press(`${PANEL} >> role:button[Send]`);
    await app.waitUntil(() => given.length > 0);

    expect(given).toEqual([[2, refused(true, "Test signing out, too")]]);
    const next = await openOne(plan);
    await calm(next.app);
    await next.app.press("role:button[Approve Plan]");
    await next.app.waitUntil(() => next.given.length > 0);
    expect(next.given).toEqual([[2, allowed()]]);
  });
});

describe("a question in the terminal", () => {
  const asked = asks("terminal", {
    refusals: { endsTurn: false, goesOn: false, withReason: false },
  });

  test("says what people can do about it", async () => {
    const { app, title, has } = await openOne(asked);

    expect(title).toBe("Codex asks something in its terminal");
    const words =
      "EvoMix can see that it waits, but not what it asks. Stop Codex, and then say what to do instead.";
    expect(has(words)).toBe(true);
    expect(app.count(ALLOW) + app.count(REFUSE) + app.count(MORE_WAYS)).toBe(0);
  });

  test("ends only with the agent", async () => {
    const stopped: string[] = [];
    const waiting = new Promise<null>(() => {});
    const stop = (session: string) => {
      stopped.push(session);
      return waiting;
    };
    const { app, given } = await openOne(asked, { answers: { "Host.stop": stop } });

    await app.press(STOP);
    await calm(app);
    for (const keys of [ALLOW_KEYS, REFUSE_KEYS]) await app.keyboard.press(keys);
    expect(stopped).toEqual([]);
    await app.press(STOP);

    expect(stopped).toEqual(["s1"]);
    expect(given).toEqual([]);
  });
});

test("VoiceOver hears what each kind of request is about", async () => {
  const said: string[] = [];
  const announce = (text: string) => said.push(text);
  const none = exact("");
  const address = { start: none, host: exact("example.com"), end: none, technical: null };
  const asked: OpenRequest[] = [
    asks("input", { text: exact("yes\nno") }),
    asks("read", { text: exact("/code/web-shop/src") }),
    asks("fetch", { address: { ...address, start: exact("https://") } }),
    asks("connect", { address, protocol: exact("https") }),
    tool(),
    asks("rights", { rights: [{ kind: "network", place: null, name: null }] }),
    asks("plan", { text: exact("## Stay signed in\n\nFirst") }),
    asks("terminal"),
  ];
  const { app, wait } = await openPanel(
    Object.fromEntries(asked.map((request, place) => [place + 2, request])),
    { open: [], modules: { nsh: { announce } } },
  );

  for (const [place] of asked.entries()) {
    await wait([place + 2]);
    await app.waitUntil(() => said.length > place);
  }

  expect(said).toEqual([
    "Codex wants to type into a running program: yes",
    "Codex wants to read files: src",
    "Codex wants to read a web page: https://example.com",
    "Codex wants to connect to example.com",
    "Codex wants to use \"create_issue\" of \"github\"",
    "Codex asks for more rights: Use the network",
    "Codex has a plan: Stay signed in",
    "Codex asks something in its terminal",
  ]);
});
