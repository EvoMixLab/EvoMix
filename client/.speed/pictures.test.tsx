/**
 * The speed of adding pictures, from the table of section 12 of
 * https://github.com/EvoMixLab/EvoMix/issues/62. Not run yet: it is for an Apple silicon Mac whose
 * display is on and that does nothing else meanwhile. Make the pictures first:
 *
 *   python3 client/.speed/make-screenshots.py /tmp/evomix-speed
 *
 * Then, in the root of the repository:
 *
 *   SHELL="$PWD/crates/evomix-host/tests/stand-in/shell" nsh -v test \
 *     client/.speed/pictures.test.tsx --target macos --headless --release --fps
 *
 * Not measured here: the 8 ms of work on the interface thread for each picture, and the memory after
 * 500 pictures. Those are read from the lines with `fps`, as in long-session.test.tsx.
 */
import { expect, open, test } from "nsh/test";

const PICTURES = 20;
const FOLDER = "/tmp/evomix-speed";
/** In milliseconds. The P95 is taken over the 20 rounds of each measurement. */
const PASTE_LIMIT = 200;
const DROP_LIMIT = 1_000;
const RETURN_LIMIT = 100;

const COMPOSER = "label:Message Codex";
const PASTED = "role:button[Picture Pasted picture]";
const REMOVE_PASTED = "role:button[Remove Pasted picture]";
const numbers = Array.from({ length: PICTURES }, (_, index) => index + 1);
const addressOf = (number: number) => `file://${FOLDER}/screenshot-${number}.png`;
const pictureOf = (number: number) => `role:button[Picture screenshot-${number}.png]`;
const p95 = (times: number[]) => [...times].sort((one, other) => one - other)[Math.ceil(PICTURES * 0.95) - 1];

test(
  "pictures are added and sent at the speed of the table",
  async () => {
    const setup = { session: "pictures", folder: "/private/tmp", agent: "codex", model: null };
    const storage = { "draft.new": JSON.stringify({ text: "pictures", message: "first", setup }) };
    const app = await open("../App.tsx", { width: 1200, height: 800, storage });

    // Never the Codex of the person who runs this.
    await app.waitFor("role:button[Codex]");
    await app.press("role:button[Codex]");
    await app.waitFor("role:menuitemradio[/stand-in/]");
    await app.keyboard.press("escape");
    await app.press("role:button[Send]");
    await app.press("role:button[Trust and Start]");
    await app.waitFor("role:treeitem[/^pictures, Finished/]", { timeout: 60_000 });
    await app.press("role:treeitem[/^pictures, /]");
    await app.waitFor(COMPOSER);

    // ⌘V with one screenshot, until it can be seen. Each one is removed again before the next.
    const pasted: number[] = [];
    for (const number of numbers) {
      const begin = Date.now();
      await app.paste(COMPOSER, { files: [addressOf(number)] });
      await app.waitFor(PASTED);
      pasted.push(Date.now() - begin);
      await app.press(REMOVE_PASTED);
      await app.waitFor(PASTED, { state: "gone" });
    }
    console.log(`pasted in ${pasted.join(", ")} ms`);
    expect(p95(pasted)).toBeLessThan(PASTE_LIMIT);

    // Dropping 20 screenshots, until the last one can be seen. The queue adds them in order.
    const dropping = Date.now();
    await app.dropFiles(COMPOSER, numbers.map(addressOf));
    await app.waitFor(pictureOf(PICTURES));
    const dropped = Date.now() - dropping;
    console.log(`dropped ${PICTURES} in ${dropped} ms`);
    expect(dropped).toBeLessThan(DROP_LIMIT);

    // Return with 20 pictures, until the message stands in the conversation.
    const returned: number[] = [];
    for (const round of numbers) {
      if (round > 1) {
        await app.dropFiles(COMPOSER, numbers.map(addressOf));
        await app.waitFor(pictureOf(PICTURES));
      }
      const text = `Round ${round}.`;
      await app.type(COMPOSER, text);
      const begin = Date.now();
      await app.submit(COMPOSER);
      await app.waitFor(`text:${text}`);
      returned.push(Date.now() - begin);
    }
    console.log(`returned in ${returned.join(", ")} ms`);
    expect(p95(returned)).toBeLessThan(RETURN_LIMIT);
  },
  900_000,
);
