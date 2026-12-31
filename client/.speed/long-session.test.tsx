/**
 * Checks 8 and 9 of https://github.com/EvoMixLab/EvoMix/issues/13. Run it by hand in the root of the
 * repository, on an Apple silicon Mac whose display is on and that does nothing else meanwhile:
 *
 *   SHELL="$PWD/crates/evomix-host/tests/stand-in/shell" nsh -v test \
 *     client/.speed/long-session.test.tsx --target macos --headless --release --fps
 *
 * Check 9 is about the lines with `fps` while it scrolls. Their `frame` is the time of the main
 * thread for one frame: the mean, the median, 95 % and the longest of the last 120.
 */
import { expect, open, test } from "nsh/test";

/** Each step is an answer and a tool call, which are three events. */
const STEPS = 3_333;
const OPENINGS = 20;
/** In milliseconds. */
const LIMIT = 1_000;

const FIRST_STEP = "text:Now step 1.";
const LAST_WORDS = "text:The last words.";

test(
  "a session with 10,000 events opens fast and scrolls smoothly",
  async () => {
    const text = `work ${STEPS}`;
    const setup = { session: "long", folder: "/private/tmp", agent: "codex", model: null };
    const draft = JSON.stringify({ text, message: "first", setup });
    const storage = { "draft.new": draft };
    const app = await open("../App.tsx", { width: 1200, height: 800, storage });

    // Never the Codex of the person who runs this.
    await app.waitFor("role:button[Codex]");
    await app.press("role:button[Codex]");
    await app.waitFor("role:menuitemradio[/stand-in/]");
    await app.keyboard.press("escape");
    await app.press("role:button[Send]");
    await app.press("role:button[Trust and Start]");
    await app.waitFor(`role:treeitem[/^${text}, Finished/]`, { timeout: 60_000 });

    const times: number[] = [];
    while (times.length < OPENINGS) {
      await app.press("role:button[New Session]");
      await app.waitFor(LAST_WORDS, { state: "gone" });
      const begin = Date.now();
      await app.press(`role:treeitem[/^${text}, /]`);
      await app.waitFor(LAST_WORDS);
      times.push(Date.now() - begin);
    }
    times.sort((one, other) => one - other);
    console.log(`opened in ${times.join(", ")} ms`);
    expect(times[Math.ceil(OPENINGS * 0.95) - 1]).toBeLessThan(LIMIT);

    console.log("begins to scroll");
    while (app.count(FIRST_STEP) === 0) await app.scroll("id:conversation", -3_000);
    console.log("has scrolled");
  },
  300_000,
);
