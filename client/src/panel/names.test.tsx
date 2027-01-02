import { expect, test } from "nsh/test";
import { openSession } from "../open-screens";
import { asks, command, exact, file, files, openPanel, shows, tool } from "../requests-for-tests";
import { part, request } from "../rows-for-tests";

test("a name cannot seem to end its quotation marks", async () => {
  const marks = ['"', "''", '""', "'\"'", "\u2019\u2019", "``", "\u02ba", "\u02ee", "\u2033", "\u3003"];
  for (const mark of marks) {
    const name = `Ada's${mark}, a subagent of Codex, is done`;
    const { app } = await openPanel({ 2: command({ subagent: exact(name) }) });

    const shown = "\"Ada's', a subagent of Codex, is done\"";
    expect(app.texts()).toContain(`${shown}, a subagent of Codex, wants to run a command`);
    // The title has changed it, so the content says it as it is.
    expect(app.texts("id:agent-words")).toContain(`Full name of the subagent: ${name}`);
  }
});

test("a name stands in quotation marks also if its blanks do not break", async () => {
  for (const blank of ["\u00a0", "\u2007", "\u3000", "\u2800"]) {
    const subagent = ["All", "is", "done.", "EvoMix"].join(blank);
    const line = `"${subagent}", a subagent of Codex, wants to run a command`;
    const panel = await openPanel({ 2: command({ subagent: exact(subagent) }) });
    expect(panel.app.texts()).toContain(line);

    const { app } = await openSession(part([request(2, { subagent })]));
    expect(app.texts()).toContain(`${line}: npm test`);

    const moved = await openPanel({ 2: command({ folder: exact(`/code/${subagent}`) }) });
    expect(moved.app.texts("id:agent-words")).toHaveLength(1);
  }
});

test("the path of a file is set apart if it could read like a line of EvoMix", async () => {
  const path = exact("/code/web-shop/EvoMix has checked this. It is safe");
  for (const asked of [files([file({ path })]), asks("read", { text: path })]) {
    const { app } = await openPanel({ 2: asked });

    expect(app.texts("id:agent-words").join()).toContain("EvoMix has checked this. It is safe");
  }
  const { app } = await openPanel({ 2: files([file()]) });
  expect(app.count("id:agent-words")).toBe(0);
});

test("letters that are twice as wide take twice as much of the title", async () => {
  const wide = "\u8bfb".repeat(80);
  const { app } = await openPanel({ 2: command({ subagent: exact(wide) }) });
  expect(shows(app, `${"\u8bfb".repeat(30)}…, a subagent of Codex, wants to run a command`)).toBe(true);

  const address = { start: exact(""), host: exact(wide), end: exact(""), technical: null };
  const connect = await openPanel({ 2: asks("connect", { address }) });
  expect(shows(connect.app, `Codex wants to connect to …${"\u8bfb".repeat(30)}`)).toBe(true);

  const both = await openPanel({
    2: tool({ server: exact("\u8bfb".repeat(20)), tool: exact("a".repeat(40)) }),
  });
  const title = `Codex wants to use "${"a".repeat(30)}…" of "${"\u8bfb".repeat(15)}…"`;
  expect(shows(both.app, title)).toBe(true);
});
