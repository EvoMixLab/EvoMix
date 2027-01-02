import { describe, expect, test } from "nsh/test";
import type { App } from "nsh/test";
import { problem } from "../open-screens";
import {
  ALLOW,
  allowed,
  calm,
  command,
  COMPOSER,
  exact,
  file,
  files,
  MORE_WAYS,
  offer,
  openPanel,
  PANEL,
  REFUSE,
  refused,
  sameCommand,
  shows,
} from "../requests-for-tests";
import { answer, message } from "../rows-for-tests";

const FIELD = "label:What should Codex do instead?";
const WITH_REASON = "role:menuitem[Refuse with a Reason…]";
const LET_GO_ON = "role:menuitem[Refuse and Let Codex Go On]";
const GO_ON = "role:button[Refuse and Go On]";
/** The composer asks for a message with these words. */
const TOLD_TO_WAIT = "text:Tell Codex what to do instead";

/** Opens the field for what the agent should do instead. */
async function writeReason(app: App) {
  await calm(app);
  await app.press(MORE_WAYS);
  await app.press(WITH_REASON);
  await app.waitFor(FIELD);
  await calm(app);
}

describe("a yes", () => {
  test("counts once, and closes the panel", async () => {
    const { app, given } = await openPanel({ 2: command({ offers: [sameCommand] }) });

    await calm(app);
    await app.press(ALLOW);

    expect(given).toEqual([[2, allowed()]]);
    expect(app.count(PANEL)).toBe(0);
  });

  test("counts for the session once somebody has checked that", async () => {
    const { app, given } = await openPanel({ 2: command({ offers: [sameCommand] }) });
    const box = "role:checkbox[Allow exactly this command for this session]";

    expect(shows(app, "Only in this folder. Until you stop Codex or quit EvoMix.")).toBe(true);
    await calm(app);
    await app.press(box);
    expect(app.count(ALLOW)).toBe(0);
    await app.press("role:button[Allow for This Session]");

    expect(given).toEqual([[2, allowed(0)]]);
  });

  test("says how far it goes for a subagent, for any folder and for files", async () => {
    const offers = [offer("sameCommand")];
    const same = [offer("sameFiles")];
    const { app } = await openPanel({
      2: command({ offers, onlySubagent: true, subagent: exact("Explore") }),
      3: files([file(), file({ path: exact("/code/web-shop/b.ts") })], { offers: same }),
      4: files([file({ kind: "move", to: exact("/code/web-shop/b.ts") })], {
        topic: "move",
        offers: same,
      }),
    });

    const details = [
      "In any folder, however it is run.",
      "Only when this subagent asks.",
      "Until you stop Codex or quit EvoMix.",
    ];
    expect(shows(app, details.join(" "))).toBe(true);
    // Of a moved file, it covers both places.
    for (const title of ["Codex wants to change 2 files", "Codex wants to move a file"]) {
      await app.press("role:button[Next Request]");
      await app.waitUntil(() => shows(app, title));
      const box = "role:checkbox[Allow more changes to these 2 files for this session]";
      expect(app.count(box)).toBe(1);
    }
  });
});

describe("a no", () => {
  test("lets the agent wait for what to do instead", async () => {
    const { app, given } = await openPanel({ 2: command() });

    await app.hover(REFUSE);
    await app.waitUntil(() => shows(app, "Codex stops and waits for your next message"));
    await calm(app);
    await app.press(REFUSE);
    expect(given).toEqual([[2, refused()]]);
    expect(app.count(TOLD_TO_WAIT)).toBe(1);
    await app.keyboard.press("x");
    expect(app.value(COMPOSER)).toBe("x");
    await app.press("role:button[Send]");

    expect(app.count(TOLD_TO_WAIT)).toBe(0);
  });

  test("lets the agent go on with a message that it has not taken yet", async () => {
    const rows = [message(1, "Go"), message(2, "Use pnpm", "waiting")];
    const { app, report, wait } = await openPanel({ 3: command() }, { rows });

    await app.hover(REFUSE);
    await app.waitUntil(() => shows(app, "Codex goes on with your message"));
    await calm(app);
    await app.press(REFUSE);
    await app.waitFor(PANEL, { state: "gone" });
    expect(app.count(TOLD_TO_WAIT)).toBe(0);
    await wait([]);
    await report("s1", { taken: 2, rows: [answer(4, "I use pnpm now.")] });
    await app.waitUntil(() => shows(app, "I use pnpm now."));

    expect(app.count(TOLD_TO_WAIT)).toBe(0);
  });

  test("can let the agent go on", async () => {
    const { app, given } = await openPanel({ 2: command() });

    await calm(app);
    await app.press(MORE_WAYS);
    await app.press(LET_GO_ON);

    await app.waitUntil(() => given.length > 0);
    expect(given).toEqual([[2, refused(true)]]);
  });

  test("with a reason goes to the agent with Return", async () => {
    const { app, given } = await openPanel({ 2: command() });

    await writeReason(app);
    expect(shows(app, "Codex goes on right away and gets this as a message from you.")).toBe(true);
    expect(app.accessibility(GO_ON)?.disabled).toBe(true);
    await app.keyboard.press("enter");
    expect(given).toEqual([]);
    await app.type(FIELD, "We use pnpm here");
    await app.keyboard.press("enter");

    await app.waitUntil(() => given.length > 0);
    expect(given).toEqual([[2, refused(true, "We use pnpm here")]]);
    expect(app.value(COMPOSER)).toBe("");
  });

  test("can be taken back before it is sent, and keeps what was written", async () => {
    const { app, given } = await openPanel({ 2: command() });

    for (const before of ["", "We use pnpm here"]) {
      await writeReason(app);
      expect(app.value(FIELD)).toBe(before);
      if (!before) await app.type(FIELD, "We use pnpm here");
      await app.keyboard.press("escape");
      await app.waitFor(FIELD, { state: "gone" });
    }
    await calm(app);
    await app.press(ALLOW);

    expect(given).toEqual([[2, allowed()]]);
  });

  test("to a subagent never ends the turn", async () => {
    const refusals = { endsTurn: false, goesOn: true, withReason: true };
    const { app, given } = await openPanel({
      2: command({ refusals, subagent: exact("Explore") }),
    });

    await calm(app);
    await app.hover(REFUSE);
    await app.waitUntil(() => shows(app, "Explore goes on without this"));
    await app.press(MORE_WAYS);
    await app.waitFor(WITH_REASON);
    expect(app.count(LET_GO_ON)).toBe(0);
    await app.keyboard.press("escape");
    await app.waitFor(WITH_REASON, { state: "gone" });
    await app.press(REFUSE);

    expect(given).toEqual([[2, refused(true)]]);
    expect(app.count(TOLD_TO_WAIT)).toBe(0);
  });

  test("has no menu if there is no other way", async () => {
    const refusals = { endsTurn: true, goesOn: false, withReason: false };
    const { app } = await openPanel({ 2: command({ refusals }) });

    expect(app.count(REFUSE)).toBe(1);
    expect(app.count(MORE_WAYS)).toBe(0);
  });
});

describe("an answer", () => {
  test("that the host does not take can be given again", async () => {
    const full = problem("database", null, "disk is full");
    const { app, given } = await openPanel({ 2: command() }, { takes: () => full });

    await calm(app);
    await app.press(ALLOW);
    await app.waitUntil(() => shows(app, "EvoMix could not send this answer."));
    expect(shows(app, "disk is full")).toBe(true);
    await app.press(ALLOW);

    expect(given).toEqual([[2, allowed()], [2, allowed()]]);
  });

  test("with a reason that is too long for the agent says so", async () => {
    const tooLong = problem("tooLong", null, "the answer does not fit");
    const { app } = await openPanel({ 2: command() }, { takes: () => tooLong });

    await writeReason(app);
    await app.type(FIELD, "We use pnpm here");
    await app.press(GO_ON);
    await app.waitUntil(() => shows(app, "This message is too long for Codex."));

    expect(shows(app, "the answer does not fit")).toBe(false);
    expect(app.value(FIELD)).toBe("We use pnpm here");
  });

  test("that came too late closes the panel and keeps what was written", async () => {
    const { app } = await openPanel({ 2: command() }, { takes: () => problem("settled", null) });

    await writeReason(app);
    await app.type(FIELD, "We use pnpm here");
    await app.press(GO_ON);

    await app.waitFor(PANEL, { state: "gone" });
    expect(app.value(COMPOSER)).toBe("We use pnpm here");
  });

  test("somewhere else closes the panel and keeps what was written", async () => {
    const { app, wait } = await openPanel({ 2: command() });

    await app.type(COMPOSER, "And then");
    await writeReason(app);
    await app.type(FIELD, "We use pnpm here");
    await wait([]);

    expect(app.count(PANEL)).toBe(0);
    await app.waitUntil(() => app.value(COMPOSER) === "And then\nWe use pnpm here");
  });
});

describe("several requests", () => {
  const three = {
    2: command(),
    3: command({ text: exact("ls") }),
    5: command({ text: exact("rm") }),
  };

  test("show one after the other, the oldest first", async () => {
    const { app, given } = await openPanel(three);

    expect(shows(app, "1 of 3") && shows(app, "npm test")).toBe(true);
    await app.press("role:button[Next Request]");
    expect(shows(app, "2 of 3") && shows(app, "ls")).toBe(true);
    await calm(app);
    await app.press(ALLOW);
    await app.waitUntil(() => shows(app, "rm"));
    expect(shows(app, "2 of 2")).toBe(true);
    await calm(app);
    await app.press(ALLOW);
    await app.waitUntil(() => shows(app, "npm test"));

    expect(given.map(([number]) => number)).toEqual([3, 5]);
    expect(app.count("role:button[Next Request]")).toBe(0);
  });

  test("leave the one on the screen where it is when another one comes", async () => {
    const { app, wait } = await openPanel(three);

    await app.press("role:button[Next Request]");
    await app.press("role:button[Next Request]");
    expect(shows(app, "rm")).toBe(true);
    await wait([2, 5]);
    expect(shows(app, "2 of 2") && shows(app, "rm")).toBe(true);
    await app.press("role:button[Previous Request]");

    expect(shows(app, "1 of 2") && shows(app, "npm test")).toBe(true);
  });

  test("leave the older one where it is when a newer one comes", async () => {
    const answer = async (app: App) => {
      await calm(app);
      await app.press(ALLOW);
    };
    // The later one has its answer, or it has ended without one.
    for (const end of [answer, async () => {}]) {
      const { app, wait } = await openPanel(three, { open: [2, 3] });
      await app.press("role:button[Next Request]");
      await end(app);
      await wait([2]);
      await app.waitUntil(() => shows(app, "npm test"));

      await wait([2, 5]);

      expect(shows(app, "1 of 2") && shows(app, "npm test")).toBe(true);
    }
  });

  test("leave the one that somebody has gone to while an answer was on its way", async () => {
    let arrive = (_problem: null) => {};
    const waiting = new Promise<null>((resolve) => (arrive = resolve));
    const { app } = await openPanel(three, { takes: () => waiting });

    await calm(app);
    await app.press(ALLOW);
    await app.press("role:button[Next Request]");
    await app.press("role:button[Next Request]");
    await app.waitUntil(() => shows(app, "rm"));
    arrive(null);
    await app.waitUntil(() => shows(app, "1 of 2") || shows(app, "2 of 2"));

    expect(shows(app, "2 of 2") && shows(app, "rm")).toBe(true);
  });
});
