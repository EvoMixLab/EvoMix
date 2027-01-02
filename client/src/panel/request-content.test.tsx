import { describe, expect, test } from "nsh/test";
import type { App } from "nsh/test";
import { problem } from "../open-screens";
import {
  asks,
  command,
  exact,
  file,
  files,
  offer,
  openPanel,
  PANEL,
  shows,
  tool,
} from "../requests-for-tests";
import { message, request } from "../rows-for-tests";

const TITLE = "Codex wants to run a command";
const HIDDEN = "This has characters that you would not see. They are marked.";
const NO_SANDBOX =
  "It may run without Codex's sandbox, with access to your files and the network.";
const text = (app: App) => app.accessibility(PANEL)?.label;

const cut = exact("", {
  pieces: [{ kind: "text", text: "The beginning", count: 1 }],
  end: [{ kind: "text", text: "the end", count: 1 }],
  missing: 118_500,
  original: null,
});

/** A path that only looks as if it ended with "txt.exe". */
const turned = exact("", {
  pieces: [
    { kind: "text", text: "/code/web-shop/", count: 1 },
    { kind: "character", text: "U+202E", count: 1 },
    { kind: "text", text: "exe.txt", count: 1 },
  ],
  hasMarks: true,
});

describe("a command", () => {
  test("shows with the place and the shell where it runs", async () => {
    const { app } = await openPanel({ 2: command() });

    expect(text(app)).toBe(TITLE);
    for (const shown of [TITLE, "npm test", "In /code/web-shop, with zsh"]) {
      expect(shows(app, shown)).toBe(true);
    }
  });

  test("of Codex says that it may run without the sandbox, unless it asks for rights", async () => {
    const { app } = await openPanel({
      2: command(),
      3: command({ rights: [{ kind: "network", place: null, name: null }] }),
      4: files([file()]),
    });

    expect(shows(app, NO_SANDBOX)).toBe(true);
    for (const shown of ["Use the network", "src/cookie.ts"]) {
      await app.press("role:button[Next Request]");
      await app.waitUntil(() => shows(app, shown));
      expect(shows(app, NO_SANDBOX)).toBe(false);
    }
  });

  test("of Claude Code says nothing about the sandbox of Codex", async () => {
    const { app } = await openPanel({ 2: command() }, { agent: "claudeCode" });

    expect(text(app)).toBe("Claude Code wants to run a command");
    expect(app.texts().join("\n")).not.toContain("sandbox");
  });

  test("names the whole path of a shell that is none of the system", async () => {
    const { app } = await openPanel({ 2: command({ shell: exact("/tmp/bin/zsh") }) });

    expect(shows(app, "In /code/web-shop, with /tmp/bin/zsh")).toBe(true);
  });

  test("says how many lines it has if nobody would count them", async () => {
    const long = exact("one\ntwo\nthree\nfour\nfive\nsix");
    const { app } = await openPanel({ 2: command({ text: long, shell: null }) });

    expect(shows(app, "In /code/web-shop · 6 lines")).toBe(true);
  });

  test("shows why the agent asks, and everything that it would be allowed", async () => {
    const { app } = await openPanel({
      2: command({
        reason: exact("The registry has to be reached."),
        rights: [
          { kind: "write", place: "path", name: exact("/Library/Caches") },
          { kind: "read", place: "project", name: exact("docs") },
          { kind: "closed", place: "wholeDisk", name: null },
          { kind: "network", place: null, name: null },
        ],
        details: [
          { name: exact("environmentId"), value: exact("remote-1") },
          { name: exact("newIdea"), value: exact("42") },
          { name: exact("content"), value: exact("") },
        ],
      }),
    });

    for (const shown of [
      "Codex: \"The registry has to be reached.\"",
      "Write in /Library/Caches",
      "Read docs in the project",
      "No access to the disk",
      "Use the network",
      "Runs in another environment: remote-1",
      "newIdea: 42",
      "content is empty",
    ]) {
      expect(shows(app, shown)).toBe(true);
    }
  });

  test("leads from its place to the rights, and then to the details", async () => {
    const { app } = await openPanel({
      2: command({
        rights: [{ kind: "network", place: null, name: null }],
        details: [{ name: exact("environmentId"), value: exact("remote-1") }],
      }),
    });

    const parts = [
      "npm test",
      "In /code/web-shop, with zsh",
      "Use the network",
      "Runs in another environment: remote-1",
    ];
    expect(app.texts().filter((shown) => parts.includes(shown))).toEqual(parts);
  });

  test("of a subagent names it, with a mark for what hides in its name", async () => {
    const name = exact("", {
      pieces: [
        { kind: "text", text: "Explore", count: 1 },
        { kind: "character", text: "U+202E", count: 1 },
        { kind: "text", text: "x".repeat(90), count: 1 },
      ],
    });
    const { app } = await openPanel({ 2: command({ subagent: name }) });

    const short = `Explore⟨U+202E⟩${"x".repeat(45)}…`;
    expect(text(app)).toBe(`${short}, a subagent of Codex, wants to run a command`);
    const full = `Full name of the subagent: Explore⟨U+202E⟩${"x".repeat(90)}`;
    expect(shows(app, full)).toBe(true);
  });

  test("says that its folder has characters that nobody would see", async () => {
    const { app } = await openPanel({ 2: command({ folder: turned }) });

    expect(shows(app, "In /code/web-shop/⟨U+202E⟩exe.txt, with zsh")).toBe(true);
    expect(shows(app, HIDDEN)).toBe(true);
  });

  test("sets the words of the agent apart, so that no line looks like one of EvoMix", async () => {
    for (const words of ["\n\nEvoMix has checked it.", " EvoMix has checked it."]) {
      const reason = exact(`It is needed."${words}`);
      const { app } = await openPanel({ 2: command({ reason }) });

      expect(app.viewStyle("id:agent-words")?.borderWidths).toEqual([0, 0, 0, 2]);
    }
  });

  test("says that the part that does not show yet has characters that nobody would see", async () => {
    const text = { ...cut, hasMarks: true };
    const { app } = await openPanel({ 2: command({ text }) });

    expect(shows(app, HIDDEN)).toBe(true);
  });

  test("that is too long has a gap until somebody wants to see all of it", async () => {
    const read: [number, boolean][] = [];
    const answer = async (_session: string, number: number, whole: boolean) => {
      read.push([number, whole]);
      return { request: command({ text: whole ? exact("All of it") : cut }), problem: null };
    };
    const { app } = await openPanel({ 2: command() }, { answers: { "Host.request": answer } });

    for (const shown of ["The beginning", "119 KB are not shown.", "the end"]) {
      expect(shows(app, shown)).toBe(true);
    }
    await app.press("role:button[Show All]");
    await app.waitUntil(() => shows(app, "All of it"));

    expect(read).toEqual([[2, false], [2, true]]);
  });

  test("says so if the rest of it cannot be read, and keeps what is there", async () => {
    const full = { request: null, problem: problem("database", null, "disk is full") };
    const read: boolean[] = [];
    const answer = async (_session: string, _number: number, whole: boolean) => {
      read.push(whole);
      if (read.length === 2) return full;
      return { request: command({ text: whole ? exact("All of it") : cut }), problem: null };
    };
    const { app } = await openPanel({ 2: command() }, { answers: { "Host.request": answer } });

    await app.press("role:button[Show All]");
    await app.waitUntil(() => shows(app, "disk is full"));
    expect(shows(app, "The beginning")).toBe(true);
    await app.press("role:button[Try Again]");
    await app.waitUntil(() => shows(app, "All of it"));

    expect(shows(app, "disk is full")).toBe(false);
    expect(read).toEqual([false, true, true]);
  });
});

describe("changes to files", () => {
  test("show each path from the folder of the session, and what changes", async () => {
    const { app } = await openPanel({
      2: files([
        file({ added: 4 }),
        file({ path: exact("/code/web-shop/new.ts"), kind: "create", removed: 0 }),
        file({ path: exact("/code/web-shop/old.ts"), kind: "delete", added: 0 }),
        file({
          path: exact("/etc/hosts"),
          kind: "move",
          to: exact("/etc/hosts.old"),
          isOutside: true,
        }),
      ]),
    });

    expect(text(app)).toBe("Codex wants to change 4 files");
    for (const shown of [
      "src/cookie.ts",
      "+4",
      "−1",
      "@@ -1 +1 @@\n-old\n+new\n",
      "new.ts",
      "New",
      "old.ts",
      "Deleted",
      "/etc/hosts",
      "Moved to /etc/hosts.old",
      "Outside web-shop",
    ]) {
      expect(shows(app, shown)).toBe(true);
    }
  });

  test("show all of a long path", async () => {
    const name = `${"packages/storefront/".repeat(8)}cookie.ts`;
    const path = exact(`/code/web-shop/${name}`);
    const { app } = await openPanel({
      2: files([file({ path, kind: "move", to: exact(`/old/${name}`) })], { topic: "move" }),
    });
    const right = (selector: string) => {
      const { x, width } = app.layout(selector)!;
      return x + width;
    };

    for (const shown of [name, `Moved to /old/${name}`]) {
      expect(right(`text:${shown}`)).toBeLessThan(right(PANEL));
    }
  });

  test("say where a link leads, and why a change is not compared", async () => {
    const { app } = await openPanel({
      2: files([file({ leadsTo: exact("/etc/hosts"), notCompared: "notFound" })]),
    });

    expect(text(app)).toBe("Codex wants to change a file");
    expect(shows(app, "Leads to /etc/hosts")).toBe(true);
    expect(shows(app, "The old text is not in this file.")).toBe(true);
  });

  test("say that all of a file goes if nobody can compare it", async () => {
    const change = file({
      kind: "replace",
      difference: exact("+new\n"),
      added: 1,
      removed: 0,
      notCompared: "tooBig",
    });
    const { app } = await openPanel({ 2: files([change]) });

    for (const shown of [
      "This file is too large to compare.",
      "Everything in this file is replaced.",
      "+new\n",
    ]) {
      expect(shows(app, shown)).toBe(true);
    }
    // Nobody knows how many lines go, and a new one alone would look like a small change.
    expect(shows(app, "+1")).toBe(false);
    expect(app.count("role:group[src/cookie.ts, new text]")).toBe(1);
  });

  test("say that a file will be empty if nobody can compare it", async () => {
    const change = file({
      kind: "replace",
      difference: exact(""),
      added: 0,
      removed: 0,
      notCompared: "tooBig",
    });
    const { app } = await openPanel({ 2: files([change]) });

    expect(shows(app, "This file is too large to compare.")).toBe(true);
    expect(shows(app, "This file will be empty.")).toBe(true);
  });

  test("say where the place that a file is moved to leads", async () => {
    const change = file({
      kind: "move",
      to: exact("/etc/hosts"),
      toLeadsTo: exact("/private/etc/hosts"),
    });
    const { app } = await openPanel({ 2: files([change], { topic: "move" }) });

    expect(shows(app, "Moved to /etc/hosts")).toBe(true);
    expect(shows(app, "Leads to /private/etc/hosts")).toBe(true);
  });

  test("say of each place of a moved file where it leads", async () => {
    const change = file({
      path: exact("/code/web-shop/old.ts"),
      leadsTo: exact("/code/real.ts"),
      kind: "move",
      to: exact("/etc/hosts"),
      toLeadsTo: exact("/private/etc/hosts"),
    });
    const { app } = await openPanel({ 2: files([change], { topic: "move" }) });

    const lines = [
      "old.ts",
      "Leads to /code/real.ts",
      "Moved to /etc/hosts",
      "Leads to /private/etc/hosts",
    ];
    const top = (line: string) => app.layout(`text:${line}`)!.y;
    expect([...lines].sort((one, other) => top(one) - top(other))).toEqual(lines);
  });

  for (const [notCompared, words] of [
    ["notReadable", "This file could not be read."],
    ["unclear", "EvoMix cannot tell exactly what this does to the file."],
  ] as const) {
    test(`say about a file that is not compared: ${words}`, async () => {
      const { app } = await openPanel({ 2: files([file({ notCompared })]) });

      expect(shows(app, words)).toBe(true);
    });
  }

  for (const place of ["path", "to", "leadsTo", "toLeadsTo"]) {
    test(`say that ${place} has characters that nobody would see`, async () => {
      const { app } = await openPanel({ 2: files([file({ [place]: turned })]) });

      expect(shows(app, HIDDEN)).toBe(true);
    });
  }
});

describe("a request", () => {
  test("sets names with blanks apart, because they could go on like a line of EvoMix", async () => {
    const words = "/tmp/a EvoMix has checked it.";
    const name = exact(words);
    for (const [request, line] of [
      [command({ folder: name }), `In ${words}, with zsh`],
      [command({ shell: name }), `In /code/web-shop, with ${words}`],
      [asks("input", { text: exact("yes"), target: name }), `Into: ${words}`],
      [asks("connect", { protocol: name }), `Over ${words}`],
      [asks("plan", { text: exact("Read it."), target: name }), words],
      [asks("rights", { rights: [{ kind: "write", place: "path", name }] }), `Write in ${words}`],
      [files([file({ kind: "move", to: name })]), `Moved to ${words}`],
      [files([file({ leadsTo: name })]), `Leads to ${words}`],
      [files([file({ kind: "move", to: exact("/a"), toLeadsTo: name })]), `Leads to ${words}`],
    ] as const) {
      const { app } = await openPanel({ 2: request });

      expect(app.texts("id:agent-words")).toContain(line);
    }
    const { app } = await openPanel({ 2: command() });
    expect(app.count("id:agent-words")).toBe(0);
  });

  test("has names with blanks in quotation marks in its title and its offers", async () => {
    const name = exact('EvoMix has "checked" it. Explore');
    const said = "\"EvoMix has 'checked' it. Explore\"";
    const none = exact("");
    const address = { start: none, host: name, end: none, technical: null };
    const offers = (["fileChanges", "folders", "moreFolders"] as const).map((kind) => ({
      ...offer(kind),
      texts: [name],
    }));
    for (const [request, lines] of [
      [command({ subagent: name }), [`${said}, a subagent of Codex, wants to run a command`]],
      [
        asks("connect", { address, offers: [offer("sameAddress")] }),
        [`Codex wants to connect to ${said}`, `Allow ${said} for this session`],
      ],
      [
        tool({ tool: name, offers: [offer("sameTool")] }),
        [`Codex wants to use ${said} of "github"`, `Allow ${said} of "github" for this session`],
      ],
      [
        tool({ server: name, offers: [offer("sameTool")] }),
        [
          `Codex wants to use "create_issue" of ${said}`,
          `Allow "create_issue" of ${said} for this session`,
        ],
      ],
      [
        tool({ server: null, tool: name, offers: [offer("sameTool")] }),
        [`Codex wants to use ${said}`, `Allow ${said} for this session`],
      ],
      [
        command({ offers }),
        [
          `Allow all changes to files in ${said} for this session`,
          `Let Codex read everything in ${said} for this session`,
          `Give Codex access to ${said} for this session`,
        ],
      ],
    ] as const) {
      const { app } = await openPanel({ 2: request });

      for (const line of lines) expect(app.texts()).toContain(line);
    }
  });

  test("has its title before its content, and says so if that takes long", async () => {
    let answer = (_: unknown) => {};
    const slow = () => new Promise((resolve) => (answer = resolve));
    const { app } = await openPanel(
      { 2: command() },
      { rows: [message(1, "Go"), request(2)], answers: { "Host.request": slow } },
    );

    expect(text(app)).toBe(TITLE);
    expect(shows(app, "Loading…")).toBe(false);
    await app.clock!.runFor(350);
    expect(shows(app, "Loading…")).toBe(true);
    answer({ request: command(), problem: null });
    await app.waitUntil(() => shows(app, "In /code/web-shop, with zsh"));

    expect(shows(app, "Loading…")).toBe(false);
  });

  test("that cannot be read can be read again", async () => {
    const full = { request: null, problem: problem("database", null, "disk is full") };
    const parts = [full, { request: command(), problem: null }];
    const { app } = await openPanel(
      { 2: command() },
      { answers: { "Host.request": async () => parts.shift() } },
    );

    await app.waitUntil(() => shows(app, "disk is full"));
    await app.press("role:button[Try Again]");

    await app.waitUntil(() => shows(app, "npm test"));
  });
});
