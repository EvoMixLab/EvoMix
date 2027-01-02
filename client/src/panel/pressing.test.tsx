import { describe, expect, test } from "nsh/test";
import type { Attachment } from "evomix-native";
import { LOGIN } from "../gallery/pictures";
import {
  ALLOW,
  allowed,
  calm,
  command,
  COMPOSER,
  exact,
  MORE_WAYS,
  openPanel,
  PANEL,
  REFUSE,
  refused,
  sameCommand,
} from "../requests-for-tests";
import { sent } from "../rows-for-tests";

const ALLOW_KEYS = "mod+alt+enter";
const REFUSE_KEYS = "mod+alt+backspace";
const BOX = "role:checkbox[Allow exactly this command for this session]";
const WITH_REASON = "role:menuitem[Refuse with a Reason…]";
const REASON = "label:What should Codex do instead?";
const LARGE = "role:dialog[login.png]";
const login: Attachment = {
  id: "7c9e",
  kind: "picture",
  name: "login.png",
  path: null,
  size: 1_500_000,
  copy: LOGIN,
};

describe("a press", () => {
  test("does nothing until somebody can have seen the request", async () => {
    const { app, given } = await openPanel({ 2: command({ offers: [sameCommand] }) });

    await app.clock!.runFor(600);
    for (const target of [BOX, ALLOW, REFUSE]) await app.press(target);
    for (const keys of [ALLOW_KEYS, REFUSE_KEYS]) await app.keyboard.press(keys);
    expect(given).toEqual([]);
    expect(app.accessibility(ALLOW)?.busy).toBe(true);
    for (const part of [ALLOW, BOX]) {
      expect(app.viewStyle(part)?.effectiveOpacity).toBeLessThan(0.7);
    }
    await app.clock!.runFor(150);
    expect(app.accessibility(ALLOW)?.busy).toBe(false);
    for (const part of [ALLOW, BOX]) expect(app.viewStyle(part)?.effectiveOpacity).toBe(1);
    await app.press(ALLOW);

    // So the check box has not taken its press either.
    expect(given).toEqual([[2, allowed()]]);
  });

  test("does nothing right after the window has come to the front", async () => {
    const { app, given } = await openPanel({ 2: command() });

    await calm(app);
    await app.setLifecycle("inactive");
    await calm(app);
    await app.setLifecycle("active");
    await app.press(ALLOW);
    expect(given).toEqual([]);
    await calm(app);
    await app.press(ALLOW);

    expect(given).toEqual([[2, allowed()]]);
  });

  test("finds the menu still closed after the window has come to the front", async () => {
    const { app } = await openPanel({ 2: command() });

    await calm(app);
    await app.press(MORE_WAYS);
    await app.waitFor(WITH_REASON);
    await app.setLifecycle("inactive");
    await app.waitFor(WITH_REASON, { state: "gone" });
    await app.setLifecycle("active");
    await calm(app);
    expect(app.count(WITH_REASON)).toBe(0);
    await app.press(MORE_WAYS);

    await app.waitFor(WITH_REASON);
  });

  test("does nothing right after a question of EvoMix has gone", async () => {
    const { app, given } = await openPanel({ 2: command() });

    await calm(app);
    await app.quitRequest();
    await app.press("role:button[Cancel]");
    await app.press(ALLOW);
    expect(given).toEqual([]);
    await calm(app);
    await app.press(ALLOW);

    expect(given).toEqual([[2, allowed()]]);
  });

  test("does nothing until a large picture in front of the request has gone for a while", async () => {
    const rows = [sent(1, "Look", [login])];
    const { app, given } = await openPanel({ 2: command() }, { rows });

    await calm(app);
    await app.press("role:button[Picture login.png]");
    await app.waitFor(LARGE);
    for (const keys of [ALLOW_KEYS, REFUSE_KEYS]) await app.keyboard.press(keys);
    await app.press(`${LARGE} >> role:button[Close]`);
    await app.waitFor(LARGE, { state: "gone" });
    await app.press(ALLOW);
    expect(given).toEqual([]);
    await calm(app);
    await app.press(ALLOW);

    expect(given).toEqual([[2, allowed()]]);
  });

  test("does nothing right after somebody has gone back from the reason", async () => {
    const { app, given } = await openPanel({ 2: command() });

    await calm(app);
    await app.press(MORE_WAYS);
    await app.press(WITH_REASON);
    // Refuse comes back to where Back was.
    await app.press("role:button[Back]");
    await app.press(REFUSE);
    expect(given).toEqual([]);
    await calm(app);
    await app.press(REFUSE);

    expect(given).toEqual([[2, refused()]]);
  });

  test("that comes twice opens the reason, and does not send what was written before", async () => {
    const { app, given } = await openPanel({ 2: command() });
    const open = async () => {
      await calm(app);
      await app.press(MORE_WAYS);
      await app.press(WITH_REASON);
      await app.waitFor(REASON);
    };

    await open();
    await app.type(REASON, "We use pnpm here");
    await app.press("role:button[Back]");
    await open();
    await app.keyboard.press("enter");
    await app.press("role:button[Refuse and Go On]");
    expect(given).toEqual([]);
    expect(app.value(REASON)).toBe("We use pnpm here");
    await calm(app);
    await app.press("role:button[Refuse and Go On]");

    expect(given).toEqual([[2, refused(true, "We use pnpm here")]]);
  });

  test("that comes twice answers only one request", async () => {
    const { app, given } = await openPanel({ 2: command(), 3: command({ text: exact("rm") }) });

    await calm(app);
    await app.press(ALLOW);
    await app.press(ALLOW);
    await app.keyboard.press(ALLOW_KEYS);

    expect(given).toEqual([[2, allowed()]]);
  });

  test("does nothing while the answer is on its way", async () => {
    const waiting = new Promise<null>(() => {});
    const { app, given } = await openPanel({ 2: command() }, { takes: () => waiting });

    await calm(app);
    await app.press(ALLOW);
    await app.press(REFUSE);

    expect(given).toEqual([[2, allowed()]]);
  });

  test("does nothing while the agent stops", async () => {
    const waiting = new Promise<null>(() => {});
    const { app, given } = await openPanel(
      { 2: command() },
      { answers: { "Host.stop": () => waiting } },
    );

    await calm(app);
    await app.press("role:button[Stop]");
    await app.press(ALLOW);
    await app.keyboard.press(ALLOW_KEYS);

    expect(given).toEqual([]);
    expect(app.accessibility(REFUSE)?.busy).toBe(true);
  });
});

describe("the keys", () => {
  test("answer from the text field and leave its text alone", async () => {
    const { app, given, wait } = await openPanel({ 2: command(), 3: command() });

    await app.type(COMPOSER, "half");
    await calm(app);
    await app.keyboard.press(ALLOW_KEYS);
    await app.waitUntil(() => given.length > 0);
    await calm(app);
    await app.type(COMPOSER, " a text");
    await app.keyboard.press(REFUSE_KEYS);
    await app.waitUntil(() => given.length > 1);
    await wait([]);
    await app.keyboard.press(REFUSE_KEYS);

    expect(given).toEqual([[2, allowed()], [3, refused()]]);
    expect(app.value(COMPOSER)).toBe("half a text");
  });

  test("do nothing while EvoMix asks whether to quit", async () => {
    const { app, given } = await openPanel({ 2: command() });

    await calm(app);
    await app.quitRequest();
    await app.waitFor("role:dialog");
    await app.keyboard.press(ALLOW_KEYS);

    expect(given).toEqual([]);
  });

  test("Return, Space and Escape alone answer nothing", async () => {
    const { app, given } = await openPanel({ 2: command(), 3: command() });

    await calm(app);
    // The title of the next request gets the focus.
    await app.keyboard.press(ALLOW_KEYS);
    await app.waitUntil(() => given.length > 0);
    await calm(app);
    for (const key of ["enter", "space", "escape"]) await app.keyboard.press(key);

    expect(given).toEqual([[2, allowed()]]);
  });
});

test("somebody who writes goes on writing when a request appears", async () => {
  const { app, wait } = await openPanel({ 2: command() }, { open: [] });

  await app.type(COMPOSER, "Al");
  await wait([2]);
  await app.waitFor(PANEL);
  await calm(app);
  await app.keyboard.press("l");

  expect(app.value(COMPOSER)).toBe("All");
});
