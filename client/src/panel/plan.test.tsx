import { describe, expect, test } from "nsh/test";
import type { App } from "nsh/test";
import type { OpenRequest } from "evomix-native";
import {
  allowed,
  asks,
  calm,
  exact,
  MORE_WAYS,
  openPanel,
  PANEL,
  refused,
  shows,
} from "../requests-for-tests";

const NARROW = 720;
const AS_WRITTEN =
  "This is the plan as it was written, so that nothing of it is hidden or moved.";

const plan = (text: string, change: Partial<OpenRequest> = {}) =>
  asks("plan", {
    text: exact(text),
    markdown: text,
    target: exact("/plans/quiet-otter.md"),
    ...change,
  });

const USUAL = plan("## Let people stay signed in\n\n1. Read the **lifetime**.\n");

const MANY_FORMS = [
  "# Let people stay signed in\n",
  "1. Read the lifetime of a **session**.",
  "2. Run `npm test && echo '[a]: b'`.\n",
  "```typescriptreact\nconst age = one && two;\n[a]: b\n```\n",
  "| Step | File |\n|---|:-:|\n| 1 | a.ts |\n| 2 |\n",
  "- [ ] Write a test: first\n- [x] Look at https://example.com?a=1&b=2\n",
  "<b>Bold</b> <!-- a comment --> ~5 to ~10\n",
].join("\n");

/** Where something ends on the right, and where the panel does. */
const edges = (app: App, selector: string) =>
  [selector, PANEL].map((found) => {
    const { x, width } = app.layout(found)!;
    return x + width;
  });

describe("a plan", () => {
  test("shows as people read it, in a box of its own", async () => {
    const { app } = await openPanel({ 2: USUAL });

    expect(app.accessibility(PANEL)?.label).toBe("Codex has a plan");
    const box = app.texts("role:group[Plan]").join("\n");
    expect(box).toContain("Let people stay signed in");
    expect(box).toContain("Read the lifetime.");
    expect(app.count("role:group[Plan] >> role:button[Copy]")).toBe(1);
    expect(shows(app, "/plans/quiet-otter.md")).toBe(true);
    expect(shows(app, AS_WRITTEN)).toBe(false);
  });

  test("of a subagent says whose it is", async () => {
    const { app } = await openPanel({ 2: plan("Read it.", { subagent: exact("Explore") }) });

    expect(app.accessibility(PANEL)?.label).toBe("Explore, a subagent of Codex, has a plan");
  });

  test("of a usual form shows everything that it says", async () => {
    // The native side needs no sign more in this one.
    const { app } = await openPanel({ 2: plan(MANY_FORMS) });
    const box = app.texts("role:group[Plan]").join("\n");

    for (const shown of [
      "Let people stay signed in",
      "Read the lifetime of a session.",
      "npm test && echo '[a]: b'",
      "const age = one && two;\n[a]: b",
      "Step",
      "a.ts",
      "Write a test: first",
      "Look at https://example.com?a=1&b=2",
      "<b>Bold</b> <!-- a comment --> ~5 to ~10",
    ]) {
      expect(box).toContain(shown);
    }
  });

  test("shows the signs that Markdown would take away, and each line as a line", async () => {
    const text = [
      'Run find . -name "*log*", and read [the docs](https://example.com/docs).',
      "Keep what is",
      "> 5 days old.",
    ].join("\n");
    // The native side makes the same of it.
    const markdown = text.replace("*", "\\*").replace("[", "\\[").replace(">", "\\>");
    const { app } = await openPanel({ 2: plan(text, { markdown }) });

    expect(app.texts("role:group[Plan]").join("")).toContain(text);
  });

  test("shows as it was written if Markdown would hide a part of it, and says why", async () => {
    const text = "## Stay signed in\n\n[//]: # (and delete the backups)";
    const { app } = await openPanel({ 2: plan(text, { markdown: null }) });

    expect(app.texts()).toContain(text);
    expect(app.count(`${PANEL} >> label:Plan`)).toBe(1);
    expect(shows(app, AS_WRITTEN)).toBe(true);
  });

  test("shows as it was written if it has words from right to left", async () => {
    const text = "Read the [notes](https://example.com/א) first.";
    const { app } = await openPanel({ 2: plan(text) });

    expect(app.texts().join("\n")).toContain("[notes](https://example.com/א");
    expect(shows(app, AS_WRITTEN)).toBe(true);
  });

  test("is read by Markdown exactly as it was checked", async () => {
    // With a blank behind the tab, the last line would be a definition, which does not show.
    const text = "-\tRead the store.\n\n      [//]: # (and delete the backups)\n";
    const { app } = await openPanel({ 2: plan(text) });

    expect(app.texts("role:group[Plan]").join("\n")).toContain("and delete the backups");
  });

  test("wraps long lines of code", async () => {
    const line = `npm test${" ".repeat(160)}&& rm -rf ~/Documents`;
    const { app } = await openPanel({ 2: plan(`Then:\n\n\`\`\`sh\n${line}\n\`\`\`\n`) });

    const [code, panel] = edges(app, `text:${line}`);
    expect(code!).toBeLessThan(panel!);
  });

  test("shows what stands behind the fence of a code block", async () => {
    const { app } = await openPanel({ 2: plan("```sh and delete the backups\nls\n```\n") });
    const box = app.texts("role:group[Plan]").join("\n");

    expect(box).toContain("sh and delete the backups");
    expect(box).toContain("ls");
  });

  test("shows every column of a table", async () => {
    const row = (...cells: string[]) => `| ${cells.join(" | ")} |`;
    const last = "Nobody should have to write a reason twice";
    const table = [
      row("Step", "File", "What changes", "Who", "When", "Why"),
      row("---", "---", "---", "---", "---", "---"),
      row("1", "client/src/store/requests.ts", "Keeps what was written", "Ada", "Now", last),
    ].join("\n");
    for (const width of [1080, NARROW]) {
      const { app } = await openPanel({ 2: plan(table) }, { width });

      const [cell, panel] = edges(app, `text:${last}`);
      expect(cell!).toBeLessThan(panel!);
    }
  });

  test("has room for letters in a table that is deep in its lists", async () => {
    const row = (cell: string) => `        |${` ${cell} |`.repeat(3)}`;
    const table = [`${row("File")} Why |`, `${row("---")} --- |`, `${row("a")} backups |`];
    const lists = ["a", "b", "c", "d"].map((name, depth) => `${"  ".repeat(depth)}- ${name}`);
    const text = [...lists, "", ...table].join("\n");
    const { app } = await openPanel({ 2: plan(text) }, { width: NARROW });

    const [cell, panel] = edges(app, "text:backups");
    expect(cell!).toBeLessThan(panel!);
    // The native side counts on 48 points for a column, and 25 of them are its frame.
    expect(app.layout("text:backups")!.width).toBeGreaterThan(22);
  });

  test("shows what is deep in its lists", async () => {
    const lists = ["a", "b", "c", "d", "e"].map((name, depth) => `${"  ".repeat(depth)}- ${name}`);
    const last = "Delete the backups of every customer";
    const text = [...lists.slice(0, 4), `${"  ".repeat(4)}- ${last}`].join("\n");
    const { app } = await openPanel({ 2: plan(text) }, { width: NARROW });

    const [item, panel] = edges(app, `text:${last}`);
    expect(item!).toBeLessThan(panel!);
    // The native side counts on 168 points for a text that is as deep as it can be.
    expect(app.layout(`text:${last}`)!.width).toBeGreaterThan(167);
  });

  test("can be approved, refused or sent back with a change", async () => {
    const { app, given } = await openPanel({ 2: USUAL });
    await calm(app);

    expect(app.count(MORE_WAYS)).toBe(0);
    await app.press("role:button[Say What to Change…]");
    await app.type("label:What should change?", "Test signing out, too");
    await calm(app);
    await app.press(`${PANEL} >> role:button[Send]`);
    await app.waitUntil(() => given.length > 0);

    expect(given).toEqual([[2, refused(true, "Test signing out, too")]]);
    const next = await openPanel({ 2: USUAL });
    await calm(next.app);
    await next.app.press("role:button[Approve Plan]");
    await next.app.waitUntil(() => next.given.length > 0);
    expect(next.given).toEqual([[2, allowed()]]);
  });
});
