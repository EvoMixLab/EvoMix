import { describe, expect, test } from "nsh/test";
import { dropInto } from "./attachment-input";
import type { DraftBox } from "./store/drafts";

describe("a drop of a web link", () => {
  test("is returned to go in where the cursor is, and the message is not changed here", () => {
    const changes: unknown[] = [];
    const box = {
      draft: () => ({ text: "Read it", attachments: [] }),
      files: {
        add: () => undefined,
        report: () => undefined,
      },
      change: (change: unknown) => {
        changes.push(change);
      },
    } as unknown as DraftBox;

    const text = dropInto(box, { uris: [], links: ["https://example.com/page"], files: [] });

    expect(text).toBe("https://example.com/page");
    expect(changes).toEqual([]);
  });
});

describe("a drop while the message is in doubt", () => {
  test("takes neither a file nor a link, and changes nothing", () => {
    const added: unknown[] = [];
    const changes: unknown[] = [];
    // Only the parts that a drop touches are here.
    const box = {
      draft: () => undefined,
      files: {
        add: (sources: unknown[]) => {
          added.push(sources);
        },
        report: () => undefined,
      },
      change: (change: unknown) => {
        changes.push(change);
      },
    } as unknown as DraftBox;

    dropInto(box, { uris: ["file:///code/spec.pdf"], links: ["https://example.com"], files: [] });

    expect(added).toEqual([]);
    expect(changes).toEqual([]);
  });
});
