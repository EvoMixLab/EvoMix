import { describe, expect, test } from "nsh/test";
import { openScreens, session } from "../open-screens";

const LINE = "role:treeitem[/^Fix the login/]";
const MORE = "role:button[More]";

describe("the page beside the list", () => {
  test("is the one of the button or line that was pressed last", async () => {
    const { app } = await openScreens({ sessions: [session()] });
    const pages = ["text:What should the agent do?", MORE, "label:Server address"];
    const shown = () => pages.filter((page) => app.count(page) === 1);
    const selected = () => app.accessibility(LINE)?.selected;

    expect([shown(), selected()]).toEqual([[pages[0]], false]);
    await app.press(LINE);
    expect([shown(), selected()]).toEqual([[pages[1]], true]);
    await app.press("role:button[Server]");
    expect([shown(), selected()]).toEqual([[pages[2]], false]);
    await app.press("role:button[New Session]");
    expect([shown(), selected()]).toEqual([[pages[0]], false]);
  });
});

describe("the header of a session", () => {
  test("says who works on it and where", async () => {
    const { app, tell } = await openScreens({
      sessions: [session({ folder: "/Users/some/code/web-shop" })],
      modules: { os: { homedir: "/Users/some" } },
    });
    await app.press(LINE);
    expect(app.texts()).toContain("Codex · ~/code/web-shop");

    await tell([session({ agent: "claudeCode", model: "opus", folder: "/Users/somebody" })]);

    expect(app.texts()).toContain("Claude Code · opus · /Users/somebody");
  });

  test("shows its folder in the Finder", async () => {
    const shown: string[] = [];
    const revealPath = async (path: string) => void shown.push(path);
    const { app } = await openScreens({
      sessions: [session()],
      modules: { "nsh/desktop": { revealPath } },
    });

    await app.press(LINE);
    await app.press(MORE);
    await app.press("role:menuitem[Show in Finder]");

    expect(shown).toEqual(["/code/web-shop"]);
    expect(app.dialogs()).toEqual([]);
  });
});
