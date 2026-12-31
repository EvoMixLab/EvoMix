import { describe, expect, test } from "nsh/test";
import { openNarrow } from "./open-edges";

describe("decision note", () => {
  test("a long note wraps inside its column", async () => {
    const app = await openNarrow();
    const column = app.layout("id:choices")!;
    const note = app.layout("id:choices >> text:/^You refused this/")!;

    // One line is 20 points high.
    expect(note.height).toBeGreaterThanOrEqual(40);
    expect(note.x + note.width).toBeLessThanOrEqual(column.x + column.width);
  });
});
