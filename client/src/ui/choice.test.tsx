import { describe, expect, test } from "nsh/test";
import { openNarrow } from "./open-edges";

/** The texts from top to bottom, and the least height of each on the lines that it needs. */
const TEXTS = [
  ["/^Allow changes/", 40],
  ["/^cargo/ >> nth=0", 32],
  ["/^Also for/", 16],
  ["/^Only in/", 40],
  ["/^cargo/ >> nth=1", 32],
  ["/^Everywhere/", 20],
] as const;

describe("choices with long texts", () => {
  test("each text wraps in the column and starts below the one before", async () => {
    const app = await openNarrow();
    const column = app.layout("id:choices")!;

    let end = column.y;
    for (const [text, height] of TEXTS) {
      const place = app.layout(`id:choices >> text:${text}`)!;
      expect(place.y).toBeGreaterThanOrEqual(end);
      expect(place.height).toBeGreaterThanOrEqual(height);
      expect(place.x + place.width).toBeLessThanOrEqual(column.x + column.width);
      end = place.y + place.height;
    }
  });
});
