import { describe, expect, test } from "nsh/test";
import { dropInto } from "./attachment-input";
import type { DraftBox } from "./store/drafts";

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
