import { describe, expect, test } from "nsh/test";
import type { AccessibilityNode } from "nsh/test";
import type { Offer, OpenRequest, Piece } from "evomix-native";
import {
  allowed,
  asks,
  calm,
  exact,
  offer,
  openPanel,
  PANEL,
  shows,
  tool,
} from "../requests-for-tests";

const UNTIL = "Until you stop Codex or quit EvoMix.";
const none = exact("");
const host = exact("registry.npmjs.org");
const address = { start: none, host, end: none, technical: null };

const boxes = (node: AccessibilityNode): AccessibilityNode[] =>
  node.role === "checkbox" ? [node] : node.children.flatMap(boxes);

/** The label and the explanation of each offer. */
async function offersOf(request: OpenRequest, ...offers: Offer[]) {
  const screens = await openPanel({ 2: { ...request, offers } });
  const found = boxes(screens.app.accessibility(PANEL)!);
  return { ...screens, shown: found.map(({ name, description }) => [name, description]) };
}

describe("what can count for the session", () => {
  test("names an address, and how far it goes", async () => {
    const connect = asks("connect", { address, protocol: exact("https") });
    expect((await offersOf(connect, offer("sameAddress"))).shown).toEqual([
      [
        "Allow registry.npmjs.org for this session",
        `Everything over https, on the same port. ${UNTIL}`,
      ],
    ]);

    const fetch = asks("fetch", { address: { ...address, start: exact("https://") } });
    expect((await offersOf(fetch, offer("sameAddress"))).shown).toEqual([
      ["Allow registry.npmjs.org for this session", `Every page of this site. ${UNTIL}`],
    ]);
  });

  test("names what there is of an address whose host is not clear", async () => {
    for (const [technical, name] of [
      [null, "example.com/docs"],
      ["example.com", "example.com"],
      [`${"a".repeat(90)}.com`, `…${"a".repeat(76)}.com`],
    ] as const) {
      const unclear = { start: exact("example.com/docs"), host: none, end: none, technical };
      const fetch = asks("fetch", { address: unclear });
      const [[label] = []] = (await offersOf(fetch, offer("sameAddress"))).shown;

      expect(label).toBe(`Allow ${name} for this session`);
    }
  });

  test("names a tool, with its server if it has one", async () => {
    expect((await offersOf(tool(), offer("sameTool"))).shown).toEqual([
      ["Allow \"create_issue\" of \"github\" for this session", `With any input. ${UNTIL}`],
    ]);
    const own = tool({ server: null, tool: exact("WebSearch") });
    expect((await offersOf(own, offer("sameTool"))).shown).toEqual([
      ["Allow \"WebSearch\" for this session", `With any input. ${UNTIL}`],
    ]);
  });

  test("covers rights, also for one subagent only", async () => {
    const rights = asks("rights", { subagent: exact("Explore"), onlySubagent: true });
    expect((await offersOf(rights, offer("sameRights"))).shown).toEqual([
      ["Allow these rights for the whole session", `Only when this subagent asks. ${UNTIL}`],
    ]);
  });

  test("shows each rule, and says what a star means", async () => {
    const one = await offersOf(asks("command"), offer("rules", "Bash(npm test)"));
    expect(one.shown).toEqual([
      ["Allow everything that matches this rule for this session", UNTIL],
    ]);
    const two = await offersOf(asks("command"), offer("rules", "Bash(npm test *)", "Bash(ls)"));

    expect(two.shown).toEqual([
      [
        "Allow everything that matches these 2 rules for this session",
        `The * stands for any text. ${UNTIL}`,
      ],
    ]);
    for (const rule of ["Bash(npm test *)", "Bash(ls)"]) expect(shows(two.app, rule)).toBe(true);
  });

  test("covers all changes to files, and access to a folder", async () => {
    const changes = {
      ...offer("fileChanges", "/code/web-shop", "/old/web-shop"),
      commands: ["mkdir", "rm", "sed"].map((name) => exact(name)),
    };
    const folder = offer("moreFolders", "/notes");
    const allFiles =
      "Allow all changes to files in web-shop and /old/web-shop for this session";
    const access = "Give Codex access to /notes for this session";
    const both = await offersOf(asks("change"), changes, folder);

    expect(both.shown).toEqual([
      [
        allFiles,
        `Also the commands mkdir, rm, and sed there, and the same in folders that Codex's settings add and in its own worktrees, wherever they are. Not in protected places such as .git and the rest of .claude. ${UNTIL}`,
      ],
      [
        access,
        `It can read everything there. Whenever it can change or delete files in this session's folder without asking, it can do so there too. ${UNTIL}`,
      ],
    ]);

    await calm(both.app);
    await both.app.press(`role:checkbox[${access}]`);
    await both.app.press("role:button[Allow for This Session]");
    expect(both.given).toEqual([[2, allowed(1)]]);
  });

  test("covers only reading in a folder", async () => {
    const { shown } = await offersOf(asks("read"), offer("folders", "/notes"));

    expect(shown).toEqual([["Let Codex read everything in /notes for this session", UNTIL]]);
  });

  test("covers all changes to files in the folders of the session if it names none", async () => {
    const { shown } = await offersOf(asks("change"), offer("fileChanges"));

    expect(shown[0]?.[0]).toBe("For this session, allow all changes to files in its folders");
  });

  test("says that the name of a folder has characters that nobody would see", async () => {
    const pieces: Piece[] = [
      { kind: "text", text: "/notes", count: 1 },
      { kind: "character", text: "U+200B", count: 1 },
    ];
    const folder = { ...offer("folders"), texts: [exact("", { pieces, hasMarks: true })] };
    const { app, shown } = await offersOf(asks("read"), folder);

    expect(shown[0]?.[0]).toContain("/notes⟨U+200B⟩");
    expect(
      shows(app, "This has characters that you would not see. They are marked."),
    ).toBe(true);
  });
});
