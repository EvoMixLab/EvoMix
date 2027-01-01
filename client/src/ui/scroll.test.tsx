import { describe, expect, test } from "nsh/test";
import type { App } from "nsh/test";
import { openScroll } from "./open-edges";

/** How far the list is from its beginning, read from a row that is built. Rows are equally high. */
function scrolled(app: App) {
  const places = Array.from({ length: 60 }, (_, index) => app.layout(`text:Row ${index + 1}`));
  const built = places.findIndex((place) => place !== null);
  const { y, height } = places[built]!;
  return built * height - y;
}

describe("moves that had to wait together", () => {
  test("all pages count", async () => {
    const app = await openScroll();
    const end = scrolled(app);

    await app.press("role:button[Up]");
    const page = end - scrolled(app);
    await app.press("role:button[Up twice]");

    expect(page).toBeGreaterThan(0);
    expect(end - scrolled(app)).toBe(3 * page);
  });

  test("a page gives way to the end", async () => {
    const app = await openScroll();
    const end = scrolled(app);

    await app.press("role:button[Up]");
    expect(scrolled(app)).toBeLessThan(end);
    await app.press("role:button[Up and to the end]");

    expect(scrolled(app)).toBe(end);
  });
});
