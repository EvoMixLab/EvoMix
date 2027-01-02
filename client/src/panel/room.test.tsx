import { describe, expect, test } from "nsh/test";
import type { App } from "nsh/test";
import { problem } from "../open-screens";
import {
  ALLOW,
  asks,
  calm,
  command,
  COMPOSER,
  exact,
  offer,
  openPanel,
  PANEL,
  reachAllow,
  REFUSE,
  sameCommand,
  shows,
  tool,
} from "../requests-for-tests";
import { request } from "../rows-for-tests";

const BOX = "role:checkbox[Allow exactly this command for this session]";
const MORE_BELOW = "role:button[More Below]";
const ROOM = "id:conversation-room";
const AFTER_ANSWER = "Codex gets this after your answer.";
const NOT_SENT = "text:EvoMix could not send this answer.";

const lines = (count: number) =>
  exact(Array.from({ length: count }, (_, index) => `echo line ${index + 1}`).join("\n"));
const long = command({ text: lines(200), offers: [sameCommand] });

const name = (start: string) => exact(`${start}${"_and_more".repeat(12)}`);
const none = exact("");
const connect = {
  address: { start: none, host: name("d"), end: none, technical: null },
  protocol: exact("https"),
  offers: [offer("sameAddress")],
};
/** Their titles take several lines in the smallest window. Each has the button that allows it. */
const longNames = [
  [tool({ subagent: name("a"), server: name("b"), tool: name("c") }), ALLOW],
  [asks("connect", { ...connect, subagent: name("a") }), ALLOW],
  [asks("connect", connect), ALLOW],
  [asks("plan", { text: exact("Read it."), subagent: name("a") }), "role:button[Approve Plan]"],
] as const;

/** The composer shows all of it, if there is room. */
const longText = Array.from({ length: 8 }, (_, line) => `line ${line + 1}`).join("\n");

/** Opens the panel in the smallest window, below a long text in the composer if `hasDraft`. */
async function openSmallest(
  asked: Parameters<typeof openPanel>[0],
  { hasDraft = false, ...options }: Parameters<typeof openPanel>[1] & { hasDraft?: boolean } = {},
) {
  const draft = { "draft.s1": JSON.stringify({ text: longText, message: "m9" }) };
  const storage = hasDraft ? draft : undefined;
  const opened = await openPanel(asked, { width: 720, storage, ...options });
  await opened.app.setViewport(720, 480);
  if (hasDraft) await opened.app.waitUntil(() => opened.app.value(COMPOSER) === longText);
  return opened;
}

const top = (app: App, selector: string) => app.layout(selector)!.y;
const height = (app: App, selector: string) => app.layout(selector)!.height;
const bottom = (app: App, selector: string) => top(app, selector) + height(app, selector);

/** Whether all of it is inside the panel. */
const isInPanel = (app: App, selector: string) =>
  top(app, selector) >= top(app, PANEL) && bottom(app, selector) <= bottom(app, PANEL);

/** Whether all of it shows in the upper part of the panel, which can scroll. */
const isInView = (app: App, selector: string) => {
  // The check boxes below can have such a button, too.
  const below = app.count(MORE_BELOW) > 0 ? `${MORE_BELOW} >> nth=0` : REFUSE;
  return isInPanel(app, selector) && bottom(app, selector) <= top(app, below);
};

describe("the panel", () => {
  test("is as high as it has to be, and the composer stays where it is", async () => {
    const { app, wait } = await openPanel({ 2: command() }, { open: [] });
    const before = top(app, COMPOSER);

    await wait([2]);
    await app.waitFor(ALLOW);

    expect(top(app, COMPOSER)).toBe(before);
    expect(height(app, PANEL)).toBeLessThan(220);
    expect(app.count(MORE_BELOW)).toBe(0);
  });

  test("takes at most two thirds of the room, and all of it if somebody wants that", async () => {
    const { app } = await openPanel({ 2: long });
    await app.waitFor(ALLOW);
    const room = height(app, ROOM);

    expect(Math.abs(height(app, PANEL) - (room * 2) / 3)).toBeLessThan(2);
    await app.press("role:button[Show Larger]");
    expect(height(app, PANEL)).toBeGreaterThan(room - 20);
    expect(height(app, PANEL)).toBeLessThan(room + 1);
    await app.press("role:button[Show Smaller]");

    expect(Math.abs(height(app, PANEL) - (room * 2) / 3)).toBeLessThan(2);
  });

  test("shows its title, the check box and the buttons also in the smallest window", async () => {
    const { app } = await openSmallest({ 2: long });
    await app.waitFor(ALLOW);

    for (const part of [BOX, REFUSE, ALLOW, MORE_BELOW]) {
      expect(isInPanel(app, part)).toBe(true);
    }
    expect(bottom(app, PANEL)).toBeLessThan(top(app, COMPOSER));
  });

  test("shows its buttons also below long names in the smallest window", async () => {
    for (const [asked, allow] of longNames) {
      for (const open of [[2], [2, 3]]) {
        for (const hasDraft of [false, true]) {
          const { app } = await openSmallest({ 2: asked, 3: asked }, { open, hasDraft });
          await app.waitFor(allow);

          for (const part of [REFUSE, allow]) expect(isInPanel(app, part)).toBe(true);
          expect(bottom(app, PANEL)).toBeLessThan(top(app, COMPOSER));
        }
      }
    }
  });

  test("shows what is asked also beside a long message in the smallest window", async () => {
    const asked = { 2: command({ offers: [sameCommand] }) };
    const { app } = await openSmallest(asked, { hasDraft: true });
    await app.waitFor(ALLOW);

    expect(isInView(app, "text:npm test")).toBe(true);
    expect(bottom(app, BOX)).toBeLessThan(top(app, REFUSE));
    for (const part of [REFUSE, ALLOW]) expect(isInPanel(app, part)).toBe(true);
    expect(bottom(app, PANEL)).toBeLessThan(top(app, COMPOSER));

    await calm(app);
    await app.press("role:button[More Ways to Refuse]");
    await app.press("role:menuitem[Refuse with a Reason…]");
    await app.waitFor("label:What should Codex do instead?");
    await app.type("label:What should Codex do instead?", "one\ntwo\nthree");
    for (const part of ["role:button[Back]", "role:button[Refuse and Go On]"]) {
      expect(isInPanel(app, part)).toBe(true);
    }
  });

  test("takes room from a long message only while it is missing", async () => {
    const draft = { "draft.s1": JSON.stringify({ text: longText, message: "m9" }) };
    const { app, wait } = await openPanel({ 2: command() }, { open: [], storage: draft });
    await app.waitUntil(() => app.value(COMPOSER) === longText);
    const before = app.layout(COMPOSER)!;

    await wait([2]);
    await app.waitFor(ALLOW);
    expect(app.layout(COMPOSER)).toEqual(before);
    await app.setViewport(1080, 480);
    expect(height(app, COMPOSER)).toBeLessThan(before.height);
    await wait([]);

    expect(height(app, COMPOSER)).toBe(before.height);
  });

  test("has room for a reason in the smallest window", async () => {
    const { app } = await openSmallest({ 2: long });
    await calm(app);
    await app.press("role:button[More Ways to Refuse]");
    await app.press("role:menuitem[Refuse with a Reason…]");
    const field = "label:What should Codex do instead?";
    await app.waitFor(field);

    await app.type(field, "one");
    for (let line = 0; line < 8; line++) await app.keyboard.press("shift+enter");

    for (const part of [field, "role:button[Back]", "role:button[Refuse and Go On]"]) {
      expect(isInPanel(app, part)).toBe(true);
    }
    expect(bottom(app, PANEL)).toBeLessThan(top(app, COMPOSER));
  });

  test("shows in the smallest window that an answer was not sent, and its buttons", async () => {
    const takes = () => problem("database", null, "disk is full");
    const short = [command({ offers: [sameCommand] }), ALLOW] as const;
    for (const [asked, allow] of [short, ...longNames]) {
      for (const open of [[2], [2, 3]]) {
        for (const hasDraft of [false, true]) {
          const { app } = await openSmallest({ 2: asked, 3: asked }, { open, hasDraft, takes });
          await app.waitFor(allow);
          await calm(app);
          await app.press(allow);
          await app.waitFor(NOT_SENT);

          expect(isInView(app, NOT_SENT)).toBe(true);
          for (const part of [REFUSE, allow]) expect(isInPanel(app, part)).toBe(true);
          expect(bottom(app, PANEL)).toBeLessThan(top(app, COMPOSER));
        }
      }
    }
  });

  test("says that an answer was not sent where somebody who has scrolled down sees it", async () => {
    const takes = () => problem("database", null, "disk is full");
    const { app } = await openPanel({ 2: command({ text: lines(200) }) }, { takes });
    await app.waitFor(ALLOW);
    for (let page = 0; page < 3; page++) await app.press(MORE_BELOW);

    await calm(app);
    await app.press(ALLOW);
    await app.waitFor(NOT_SENT);

    expect(isInPanel(app, NOT_SENT)).toBe(true);
    expect(bottom(app, NOT_SENT)).toBeLessThan(top(app, REFUSE));
    // It stays at the start of what is asked, and so does not get in the way.
    await app.press(MORE_BELOW);
    expect(bottom(app, NOT_SENT)).toBeLessThan(top(app, PANEL));
  });

  test("shows that a reason was not sent in the smallest window", async () => {
    const takes = () => problem("database", null, "disk is full");
    const { app } = await openSmallest({ 2: long }, { takes });
    await calm(app);
    await app.press("role:button[More Ways to Refuse]");
    await app.press("role:menuitem[Refuse with a Reason…]");
    await app.type("label:What should Codex do instead?", "We use pnpm");

    await calm(app);
    await app.press("role:button[Refuse and Go On]");
    await app.waitFor(NOT_SENT);

    expect(isInPanel(app, NOT_SENT)).toBe(true);
    expect(bottom(app, NOT_SENT)).toBeLessThan(top(app, `${MORE_BELOW} >> nth=0`) + 1);
    for (const part of ["role:button[Back]", "role:button[Refuse and Go On]"]) {
      expect(isInPanel(app, part)).toBe(true);
    }
  });

  test("says that there is more below until somebody has seen it", async () => {
    const { app } = await openPanel({ 2: command({ text: lines(40) }) });
    await app.waitFor(ALLOW);

    for (let page = 0; app.count(MORE_BELOW) > 0 && page < 10; page++) {
      await app.press(MORE_BELOW);
    }

    expect(app.count(MORE_BELOW)).toBe(0);
    const place = "text:In /code/web-shop, with zsh · 40 lines";
    expect(isInPanel(app, place)).toBe(true);
    expect(bottom(app, place)).toBeLessThan(top(app, REFUSE));
  });

  test("scrolls with the page keys while it has the focus", async () => {
    const { app } = await openPanel({ 2: command({ text: lines(40) }) });
    const place = "text:In /code/web-shop, with zsh · 40 lines";
    await app.waitFor(ALLOW);
    const before = top(app, place);

    await reachAllow(app);
    await app.keyboard.press("pagedown");
    expect(top(app, place)).toBeLessThan(before);
    await app.keyboard.press("pageup");

    expect(top(app, place)).toBe(before);
  });
});

test("the composer says when the agent gets its text", async () => {
  const { app, wait } = await openPanel({ 2: command() });

  expect(shows(app, AFTER_ANSWER)).toBe(false);
  await app.type(COMPOSER, "And then");
  expect(shows(app, AFTER_ANSWER)).toBe(true);
  await wait([]);

  expect(shows(app, AFTER_ANSWER)).toBe(false);
});

test("the composer says nothing while only a subagent asks, because the agent goes on", async () => {
  const explore = command({ subagent: exact("Explore") });
  const { app, report, wait } = await openPanel({ 2: explore, 3: command() }, { open: [2] });

  await app.type(COMPOSER, "And then");
  await app.waitUntil(() => shows(app, "Explore, a subagent of Codex, wants to run a command"));
  expect(shows(app, AFTER_ANSWER)).toBe(false);
  await report("s1", { rows: [request(3)] });
  await wait([2, 3]);

  // The panel still shows the request of the subagent.
  expect(shows(app, "1 of 2") && shows(app, AFTER_ANSWER)).toBe(true);
});
