/**
 * Check 10 of https://github.com/EvoMixLab/EvoMix/issues/60. Run it by hand in the root of the
 * repository, on an Apple silicon Mac whose display is on and that does nothing else meanwhile:
 *
 *   SHELL="$PWD/client/.speed/terminal-loads" nsh -v test \
 *     client/.speed/terminal.test.tsx --target macos --headless --release --fps
 *
 * It is about the lines with `fps` while a load is played. Their `frame` is the time of the main
 * thread for one frame: the mean, the median, 95 % and the longest of the last 120.
 */
import { expect, open, test } from "nsh/test";
import type { App } from "nsh/test";

const LOADS = {
  "1": "three rows every 16 ms",
  "2": "what Claude Code prints while it answers",
  "3": "4 MB a second without a pause",
};
const OPENINGS = 20;
/** In milliseconds. */
const LIMIT = 100;

/** In milliseconds from each press on Open until the picture was there, as the app has measured. */
function openings(app: App): number[] {
  const line = app.texts().find((text) => text.startsWith("Drawn after ")) ?? "";
  return (line.match(/\d+/g) ?? []).map(Number).slice(1);
}

test(
  "a terminal is drawn fast, and the app answers meanwhile",
  async () => {
    const app = await open("./terminal.fixture.tsx", { width: 1500, height: 800 });
    await app.waitFor("text:/^ready/");
    let presses = 0;
    for (const [key, name] of Object.entries(LOADS)) {
      console.log(`begins: ${name}`);
      await app.type("label:Terminal", key);
      while (app.count(`text:/^load ${key} has ended with 200 by 50/`) === 0) {
        presses += 1;
        await app.press("role:button[/^Pressed/]");
        expect(app.count(`role:button[Pressed ${presses} times]`)).toBe(1);
        await app.wait(500);
      }
      console.log(`has ended: ${name}`);
    }

    while (openings(app).length < OPENINGS) {
      const before = openings(app).length;
      await app.press("role:button[Close]");
      await app.press("role:button[Open]");
      await app.waitUntil(() => openings(app).length > before);
    }
    const times = openings(app).sort((one, other) => one - other);
    console.log(`opened in ${times.join(", ")} ms`);
    expect(times[Math.ceil(OPENINGS * 0.95) - 1]).toBeLessThan(LIMIT);
  },
  180_000,
);
