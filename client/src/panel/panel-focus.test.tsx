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
  file,
  files,
  isInComposer,
  isOnTitle,
  openPanel,
  PANEL,
  reachAllow,
  reachComposer,
  shows,
  stepBack,
} from "../requests-for-tests";
import { LARGE, PICTURE, withPicture } from "../rows-for-tests";

const ALLOW_KEYS = "mod+alt+enter";
const FIELD = "label:What should Codex do instead?";
const ONE_WORKS = "role:dialog[An agent is still working]";
const two = { 2: command(), 3: command({ text: exact("ls") }) };

/** Takes down what VoiceOver would say. */
const listening = (said: string[]) => ({
  modules: { nsh: { announce: (text: string) => said.push(text) } },
});

/** Asks whether to quit, which stands in front of the panel until the person cancels. */
async function askToQuit(app: App) {
  await app.quitRequest();
  await app.waitFor(ONE_WORKS);
  return async () => {
    await app.press(`${ONE_WORKS} >> role:button[Cancel]`);
    await app.waitFor(ONE_WORKS, { state: "gone" });
  };
}

/** Opens the field for what the agent should do instead. */
async function writeReason(app: App) {
  await calm(app);
  await app.press("role:button[More Ways to Refuse]");
  await app.press("role:menuitem[Refuse with a Reason…]");
  await app.waitFor(FIELD);
  await calm(app);
}

describe("the focus", () => {
  test("goes to the title of the next request after an answer with the keys", async () => {
    const { app, given } = await openPanel(two);

    await reachComposer(app);
    await calm(app);
    await app.keyboard.press(ALLOW_KEYS);
    await app.waitUntil(() => shows(app, "ls"));

    expect(given.length).toBe(1);
    expect(await isOnTitle(app)).toBe(true);
  });

  test("goes to the title of the next request after an answer with Return", async () => {
    const { app, given } = await openPanel(two);

    await calm(app);
    await reachAllow(app);
    await app.keyboard.press("enter");
    await app.waitUntil(() => shows(app, "ls"));

    expect(given.length).toBe(1);
    expect(await isOnTitle(app)).toBe(true);
  });

  test("goes to the composer after the last answer", async () => {
    const { app, given } = await openPanel({ 2: command() });

    await calm(app);
    await reachAllow(app);
    await app.keyboard.press("enter");
    await app.waitFor(PANEL, { state: "gone" });

    expect(given.length).toBe(1);
    expect(await isInComposer(app)).toBe(true);
  });

  test("goes to the composer when a request ends that has it", async () => {
    const { app, wait } = await openPanel({ 2: command() });

    await reachAllow(app);
    await wait([]);

    expect(await isInComposer(app)).toBe(true);
  });

  test("goes to the title when somebody takes a reason back", async () => {
    const { app } = await openPanel({ 2: command() });

    await writeReason(app);
    await app.keyboard.press("escape");

    expect(await isOnTitle(app)).toBe(true);
  });

  test("goes into the field for what should change in a plan", async () => {
    const { app } = await openPanel({ 2: asks("plan", { text: exact("Read it.") }) });
    await calm(app);
    await app.press("role:button[Say What to Change…]");
    await app.waitFor("label:What should change?");

    await app.keyboard.press("x");

    expect(app.value("label:What should change?")).toBe("x");
  });

  test("stays with somebody who writes when a request comes back with its reason", async () => {
    const { app, wait } = await openPanel(two);

    await writeReason(app);
    await app.press("role:button[Next Request]");
    await app.waitUntil(() => shows(app, "ls"));
    await app.type(COMPOSER, "Al");
    await wait([2]);
    await app.waitFor(FIELD);
    await app.keyboard.press("l");

    expect(app.value(COMPOSER)).toBe("All");
    expect(app.value(FIELD)).toBe("");
  });

  test("goes to the title when the button that has it goes with the other requests", async () => {
    const { app, wait } = await openPanel(two);

    await reachAllow(app);
    // More ways, Refuse, Copy and Show Larger stand between it and the next request.
    await stepBack(app, 5);
    await wait([2]);
    await app.waitFor("role:button[Next Request]", { state: "gone" });

    expect(await isOnTitle(app)).toBe(true);
  });

  test("goes to the title when the way to the request before is turned off", async () => {
    const { app, wait } = await openPanel({ ...two, 5: command({ text: exact("rm") }) });

    await reachAllow(app);
    // More ways, Refuse, Copy and Show Larger stand between it and the next request.
    await stepBack(app, 5);
    await app.keyboard.press("enter");
    await app.waitUntil(() => shows(app, "ls"));
    await app.keyboard.press("tab");
    await wait([3, 5]);
    await app.waitUntil(() => shows(app, "1 of 2"));

    // The first stop after the title leads to the next request.
    await app.keyboard.press("tab");
    await app.keyboard.press("enter");
    await app.waitUntil(() => shows(app, "rm"));
  });

  test("goes to the title once the question is gone behind which its button has gone", async () => {
    const { app, wait } = await openPanel(two);
    await reachAllow(app);
    // More ways, Refuse, Copy and Show Larger stand between it and the next request.
    await stepBack(app, 5);
    const cancel = await askToQuit(app);

    await wait([2]);
    await cancel();

    expect(await isOnTitle(app)).toBe(true);
  });

  test("goes to the title once the question is gone behind which its button is off", async () => {
    const { app, wait } = await openPanel({ ...two, 5: command({ text: exact("rm") }) });
    await reachAllow(app);
    // More ways, Refuse, Copy and Show Larger stand between it and the next request.
    await stepBack(app, 5);
    await app.keyboard.press("enter");
    await app.waitUntil(() => shows(app, "ls"));
    await app.keyboard.press("tab");
    const cancel = await askToQuit(app);

    await wait([3, 5]);
    await cancel();

    // The first stop after the title leads to the next request.
    await app.keyboard.press("tab");
    await app.keyboard.press("enter");
    await app.waitUntil(() => shows(app, "rm"));
  });

  test("stays with somebody who writes after a button has gone behind a question", async () => {
    const asked = { ...two, 5: command({ text: exact("rm") }) };
    const { app, wait } = await openPanel(asked, { open: [2, 3] });
    await reachAllow(app);
    // More ways, Refuse, Copy and Show Larger stand between it and the next request.
    await stepBack(app, 5);
    const cancel = await askToQuit(app);
    await wait([2]);
    await cancel();
    await app.type(COMPOSER, "Al");

    await wait([2, 5]);
    await wait([5]);
    await app.waitUntil(() => shows(app, "rm"));
    await app.keyboard.press("l");

    expect(app.value(COMPOSER)).toBe("All");
  });

  test("follows a reason into the composer once the question in front of it is gone", async () => {
    const { app, wait } = await openPanel({ 2: command() });
    await writeReason(app);
    await app.type(FIELD, "We use pnpm");
    const cancel = await askToQuit(app);

    await wait([]);
    await app.waitUntil(() => app.value(COMPOSER) === "We use pnpm");
    await cancel();

    expect(await isInComposer(app)).toBe(true);
  });

  test("stays with somebody who has gone on before the host has the answer", async () => {
    let arrive = () => {};
    const takes = () => new Promise<null>((resolve) => (arrive = () => resolve(null)));
    const { app } = await openPanel(two, { takes });
    await calm(app);
    await app.keyboard.press(ALLOW_KEYS);
    await app.press("role:button[Next Request]");
    await app.type(COMPOSER, "Al");

    arrive();
    await app.waitFor("role:button[Previous Request]", { state: "gone" });
    await app.keyboard.press("l");

    expect(app.value(COMPOSER)).toBe("All");
  });

  test("waits while somebody looks at a large picture before the host has the answer", async () => {
    let arrive = () => {};
    const takes = () => new Promise<null>((resolve) => (arrive = () => resolve(null)));
    const { app } = await openPanel({ 2: command() }, { rows: [withPicture(1)], takes });
    await calm(app);
    await app.press("role:button[Refuse]");
    await app.press(PICTURE);
    await app.waitFor(LARGE);

    arrive();
    await app.waitFor(PANEL, { state: "gone" });
    await app.keyboard.press("x");
    expect(app.value(COMPOSER) ?? "").toBe("");
    await app.press(`${LARGE} >> role:button[Close]`);
    await app.waitFor(LARGE, { state: "gone" });

    // Codex waits for a message after a refusal.
    expect(await isInComposer(app)).toBe(true);
  });

  test("goes to the title when there is nothing more to show", async () => {
    const cut = exact("first", { missing: 118_500, original: null });
    const answer = async (_session: string, _number: number, whole: boolean) => {
      const text = whole ? exact("ls\n".repeat(60)) : cut;
      return { request: command({ text }), problem: null };
    };
    const { app } = await openPanel({ 2: command() }, { answers: { "Host.request": answer } });

    // More ways and Refuse stand between the button that allows and Show All.
    await reachAllow(app);
    await stepBack(app, 3);
    await app.keyboard.press("enter");
    await app.waitFor("role:button[Show All]", { state: "gone" });
    expect(await isOnTitle(app)).toBe(true);

    // Show Larger has the focus. After it come Copy and More Below.
    for (let stop = 0; stop < 2; stop++) await app.keyboard.press("tab");
    for (let page = 0; app.count("role:button[More Below]") > 0 && page < 10; page++) {
      await app.keyboard.press("enter");
    }
    await app.keyboard.press("tab");
    await app.keyboard.press("enter");

    expect(app.count("role:button[More Below]")).toBe(1);
    expect(app.count("role:button[Show Larger]")).toBe(1);
  });

  test("goes to the title of the request that somebody goes to", async () => {
    const { app } = await openPanel(two);

    await reachAllow(app);
    // More ways, Refuse, Copy and Show Larger stand between it and the next request.
    await stepBack(app, 5);
    await app.keyboard.press("enter");
    await app.waitUntil(() => shows(app, "ls"));

    // The first stop after the title leads back.
    await app.keyboard.press("tab");
    await app.keyboard.press("enter");
    await app.waitUntil(() => shows(app, "npm test"));
  });
});

describe("VoiceOver", () => {
  test("reads each request once when it comes into view", async () => {
    const said: string[] = [];
    const change = files([file(), file({ path: exact("/code/web-shop/b.ts") })]);
    const { app } = await openPanel(
      { 2: command({ text: exact("npm test\nnpm run lint") }), 3: change },
      listening(said),
    );

    await app.waitUntil(() => said.length > 1);
    await app.press("role:button[Next Request]");
    await app.waitUntil(() => said.length > 2);
    await calm(app);

    expect(said).toEqual([
      // The line above the list says this before somebody opens the session.
      "1 session needs an answer",
      "Codex wants to run a command: npm test",
      "Codex wants to change 2 files: src/cookie.ts, b.ts",
    ]);
  });

  test("says that an answer could not be sent", async () => {
    const said: string[] = [];
    const full = problem("database", null, "disk is full");
    const { app } = await openPanel({ 2: command() }, { takes: () => full, ...listening(said) });

    await calm(app);
    await app.press(ALLOW);
    await app.waitUntil(() => shows(app, "disk is full"));

    expect(said).toContain("EvoMix could not send this answer.");
  });

  test("finds the parts of a request in their order", async () => {
    const { app } = await openPanel({ 2: command() });
    const names = app.accessibility(PANEL)!.children.flatMap(({ name }) => name);

    expect(names.indexOf("Codex wants to run a command")).toBe(0);
    expect(names.indexOf("Command")).toBeGreaterThan(0);
    expect(names.indexOf("Refuse")).toBeGreaterThan(names.indexOf("Command"));
    expect(names.indexOf("Allow Once")).toBeGreaterThan(names.indexOf("More Ways to Refuse"));
  });

  test("hears what changes in a file before its lines", async () => {
    const { app } = await openPanel({ 2: files([file()]) });

    expect(app.count("role:group[src/cookie.ts, lines added: 1, removed: 1]")).toBe(1);
  });
});

test("a button on the right that waits keeps the focus", async () => {
  const { app, given } = await openPanel({ 2: command() });

  await reachAllow(app);
  await app.keyboard.press("enter");
  expect(given).toEqual([]);
  await calm(app);
  await app.keyboard.press("enter");

  expect(given.length).toBe(1);
  expect(app.count(ALLOW)).toBe(0);
});
