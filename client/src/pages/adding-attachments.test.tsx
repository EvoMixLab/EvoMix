import { describe, expect, test } from "nsh/test";
import type { Attachment } from "evomix-native";
import { openSession, problem, waitUntil } from "../open-screens";
import { part } from "../rows-for-tests";

const NO_ROWS = part([]);
const COMPOSER = "label:Message Codex";
const SEND = "role:button[Send]";
const ATTACH = "role:button[Attach Files]";
const SPEC = "role:button[spec.pdf, PDF, 2.4 MB]";
const BRIEF = "role:button[brief.pdf, PDF, 1.5 MB]";
const SPEC_FILE = "file:///code/spec.pdf";
const BRIEF_FILE = "file:///code/brief.pdf";
const TOO_LARGE =
  "These pictures are too large for one message. Together they can have 100 MB. Send them in several messages.";
const LARGE_MOVIE = '"movie.mov" is too large. EvoMix takes pictures of up to 50 MB and 120 megapixels.';
const FIFTY = "A message can have 50 attachments. Send the rest in another message, or attach their folder.";
const MISSING = '"spec.pdf" is no longer there. Put it back, or take it out of your message.';
const REMOVE_FAILED = 'EvoMix could not remove its copy of "spec.pdf". It is no longer in your message. disk is full';
const OLD_COPIES = "EvoMix could not remove 3 old copies.";
const UNREADABLE_DRAFT = "EvoMix cannot read your unsent message.";
const UNREADABLE_DRAFT_TEXT =
  "A newer version of EvoMix may have written it, or the file is damaged. If you write or choose something here, it is lost.";
const UNREADABLE_LIST = "EvoMix cannot read the attachments of this message.";
const UNREADABLE_LIST_TEXT =
  "The text is kept. A newer version of EvoMix may have written them. If you change, choose or send something here, they are lost.";

const spec: Attachment = {
  id: "a1",
  kind: "file",
  name: "spec.pdf",
  path: "/code/spec.pdf",
  size: 2_400_000,
  copy: null,
};
const brief: Attachment = {
  id: "a2",
  kind: "file",
  name: "brief.pdf",
  path: "/code/brief.pdf",
  size: 1_500_000,
  copy: null,
};

/** What is stored for a message in a session: its text and its attachments, in order. */
const message = (text: string, attachments: Attachment[]) =>
  JSON.stringify({ text, message: "m1", attachments });

/** The host keeps each file it is given, and records the path. */
function keeping(asked: string[]) {
  return (file: string) => {
    asked.push(file);
    return { attachment: file.endsWith("brief.pdf") ? brief : spec, problem: null };
  };
}

describe("files added to a message in a session", () => {
  test("each dropped file is added, and Send hands them over with the text", async () => {
    const asked: string[] = [];
    const sent: unknown[][] = [];
    const { app } = await openSession(NO_ROWS, {
      answers: {
        "Host.attachFile": keeping(asked),
        "Host.send": (...given: unknown[]) => {
          sent.push(given);
          return null;
        },
      },
    });

    await app.dropFiles(COMPOSER, [SPEC_FILE, BRIEF_FILE]);
    await waitUntil(() => app.layout(BRIEF) !== null);
    await app.type(COMPOSER, "Read both");
    await app.press(SEND);
    await waitUntil(() => sent.length === 1);

    expect(asked).toEqual([SPEC_FILE, BRIEF_FILE]);
    const [sentTo, , sentText, sentAttachments] = sent[0] ?? [];
    expect([sentTo, sentText, sentAttachments]).toEqual(["s1", "Read both", ["a1", "a2"]]);
  });

  test("a refused message comes back with its text and attachments in the same order", async () => {
    const { app } = await openSession(NO_ROWS, {
      answers: {
        "Host.attachFile": keeping([]),
        "Host.send": problem("attachmentTotal", null),
      },
    });

    await app.dropFiles(COMPOSER, [SPEC_FILE, BRIEF_FILE]);
    await waitUntil(() => app.layout(BRIEF) !== null);
    await app.type(COMPOSER, "Read both");
    await app.press(SEND);

    await waitUntil(() => app.texts().includes(TOO_LARGE));
    expect(app.value(COMPOSER)).toBe("Read both");
    await waitUntil(() => (app.storage()["draft.s1"] ?? "").includes('"a2"'));
    const back = JSON.parse(app.storage()["draft.s1"] ?? "null");
    expect(back.attachments.map((attachment: Attachment) => attachment.id)).toEqual(["a1", "a2"]);
  });

  test("Return does nothing while a file is still being prepared", async () => {
    const sent: unknown[][] = [];
    const finishing: ((answer: unknown) => void)[] = [];
    const { app } = await openSession(NO_ROWS, {
      answers: {
        // The host answers when the test says so. Until then the file is being prepared.
        "Host.attachFile": () => new Promise((finish) => finishing.push(finish)),
        "Host.send": (...given: unknown[]) => {
          sent.push(given);
          return null;
        },
      },
    });

    try {
      await app.dropFiles(COMPOSER, [SPEC_FILE]);
      await waitUntil(() => finishing.length === 1 && app.texts().includes("Preparing…"));
      await app.type(COMPOSER, "Read it");
      await app.submit(COMPOSER);

      expect(app.enabled(SEND)).toBe(false);
      expect(sent).toEqual([]);
    } finally {
      for (const finish of finishing) finish({ attachment: spec, problem: null });
    }
  });

  test("Remove takes an attachment out and tells the host that it is gone", async () => {
    const detached: string[] = [];
    const { app } = await openSession(NO_ROWS, {
      storage: { "draft.s1": message("Read both", [spec, brief]) },
      answers: {
        "Host.detach": (id: string) => {
          detached.push(id);
          return null;
        },
      },
    });

    await app.press("role:button[Remove spec.pdf]");
    await waitUntil(() => app.layout(SPEC) === null && detached.length === 1);

    expect(detached).toEqual(["a1"]);
    expect(app.layout(BRIEF)).not.toBeNull();
  });

  test("the attachments of an unsent message are there after a restart", async () => {
    const { app } = await openSession(NO_ROWS, {
      storage: { "draft.s1": message("Read both", [spec, brief]) },
    });

    expect(app.value(COMPOSER)).toBe("Read both");
    expect(app.layout(SPEC)).not.toBeNull();
    expect(app.layout(BRIEF)).not.toBeNull();
  });

  test("a draft that cannot be read is empty, says so, and cleans instead of keeping", async () => {
    const kept: string[][] = [];
    const cleaned: unknown[] = [];
    const { app } = await openSession(NO_ROWS, {
      storage: { "draft.s1": "{not json" },
      answers: {
        "Host.keepAttachments": (ids: string[]) => {
          kept.push(ids);
          return [];
        },
        "Host.cleanAttachments": () => {
          cleaned.push(true);
          return [];
        },
      },
    });

    await waitUntil(() => cleaned.length === 1);
    expect(kept).toEqual([]);
    expect(app.value(COMPOSER)).toBe("");
    expect(app.texts()).toContain(UNREADABLE_DRAFT);
    expect(app.texts()).toContain(UNREADABLE_DRAFT_TEXT);
  });

  test("an unreadable draft of a session that is gone does not make EvoMix clean", async () => {
    const kept: string[][] = [];
    const cleaned: unknown[] = [];
    const { app } = await openSession(NO_ROWS, {
      storage: { "draft.gone": "{not json" },
      answers: {
        "Host.keepAttachments": (ids: string[]) => {
          kept.push(ids);
          return [];
        },
        "Host.cleanAttachments": () => {
          cleaned.push(true);
          return [];
        },
      },
    });

    await waitUntil(() => kept.length === 1);
    expect(cleaned).toEqual([]);
    expect(app.texts()).not.toContain(UNREADABLE_DRAFT);
  });

  test("a message whose attachments cannot be read keeps its text and says so", async () => {
    const cleaned: unknown[] = [];
    const { app } = await openSession(NO_ROWS, {
      storage: {
        "draft.s1": JSON.stringify({ text: "Read both", message: "m1", attachments: "spec.pdf" }),
      },
      answers: {
        "Host.cleanAttachments": () => {
          cleaned.push(true);
          return [];
        },
      },
    });

    await waitUntil(() => cleaned.length === 1);
    expect(app.value(COMPOSER)).toBe("Read both");
    expect(app.texts()).toContain(UNREADABLE_LIST);
    expect(app.texts()).toContain(UNREADABLE_LIST_TEXT);
  });

  test("on start, the attachments of every draft are kept", async () => {
    const kept: string[][] = [];
    await openSession(NO_ROWS, {
      storage: { "draft.s1": message("Read both", [spec]) },
      answers: {
        "Host.keepAttachments": (ids: string[]) => {
          kept.push(ids);
          return [];
        },
      },
    });

    await waitUntil(() => kept.length === 1);
    expect(kept).toEqual([["a1"]]);
  });

  test("the paperclip adds the files that are chosen", async () => {
    const asked: string[] = [];
    const { app } = await openSession(NO_ROWS, {
      answers: { "Host.attachFile": keeping(asked) },
      modules: { "nsh/desktop": { "FileDialog.openFiles": async () => ["/code/spec.pdf"] } },
    });

    await app.press(ATTACH);
    await waitUntil(() => app.layout(SPEC) !== null);

    expect(asked).toEqual(["/code/spec.pdf"]);
  });

  test("a file that cannot be added is named above the message, and the others are added", async () => {
    const { app } = await openSession(NO_ROWS, {
      answers: {
        "Host.attachFile": (file: string) =>
          file.endsWith("movie.mov")
            ? { attachment: null, problem: problem("attachmentLarge", "movie.mov") }
            : { attachment: spec, problem: null },
      },
    });

    await app.dropFiles(COMPOSER, ["file:///code/movie.mov", SPEC_FILE]);
    await waitUntil(() => app.texts().includes(LARGE_MOVIE));

    expect(app.layout(SPEC)).not.toBeNull();
  });

  test("nothing is added that would bring a message above fifty attachments", async () => {
    const asked: string[] = [];
    const fifty = Array.from({ length: 50 }, (_unused, index) => ({
      ...spec,
      id: `f${index}`,
      name: `file${index}.pdf`,
      path: `/code/file${index}.pdf`,
    }));
    const { app } = await openSession(NO_ROWS, {
      storage: { "draft.s1": message("", fifty) },
      answers: { "Host.attachFile": keeping(asked) },
    });

    await app.dropFiles(COMPOSER, [SPEC_FILE]);
    await waitUntil(() => app.texts().includes(FIFTY));

    expect(asked).toEqual([]);
  });

  test("the next file does not wait for one that has not been answered, and the files keep their order", async () => {
    const finishing = new Map<string, (answer: unknown) => void>();
    const { app } = await openSession(NO_ROWS, {
      answers: {
        // The first file is answered last, so the second one must not wait for it.
        "Host.attachFile": (file: string) => new Promise((finish) => finishing.set(file, finish)),
      },
    });

    try {
      await app.dropFiles(COMPOSER, [SPEC_FILE, BRIEF_FILE]);
      await waitUntil(() => finishing.has(BRIEF_FILE));
      finishing.get(BRIEF_FILE)?.({ attachment: brief, problem: null });
      // The app is on a manual clock: only app.waitUntil moves it, so the screen can draw the answer.
      await app.waitUntil(() => app.layout(BRIEF) !== null);
      finishing.get(SPEC_FILE)?.({ attachment: spec, problem: null });
      await app.waitUntil(() => app.layout(SPEC) !== null);

      await app.waitUntil(() => {
        const stored = JSON.parse(app.storage()["draft.s1"] ?? "{}") as { attachments?: Attachment[] };
        return stored.attachments?.length === 2;
      });
      const stored = JSON.parse(app.storage()["draft.s1"] ?? "{}") as { attachments: Attachment[] };
      expect(stored.attachments.map((attachment) => attachment.id)).toEqual(["a1", "a2"]);
    } finally {
      for (const finish of finishing.values()) finish({ attachment: null, problem: null });
    }
  });

  test("a copy that cannot be removed is named by its file, which is no longer in the message", async () => {
    const { app } = await openSession(NO_ROWS, {
      storage: { "draft.s1": message("Read both", [spec, brief]) },
      answers: {
        "Host.detach": () => problem("attachmentRemove", "/code/attachments/a1", "disk is full"),
      },
    });

    await app.press("role:button[Remove spec.pdf]");
    await waitUntil(() => app.texts().includes(REMOVE_FAILED));

    expect(app.layout(SPEC)).toBeNull();
    expect(app.texts()).not.toContain("EvoMix could not remove a1. disk is full");
  });

  test("a file that is no longer there is named above the message, and Send takes the notice away", async () => {
    const { app } = await openSession(NO_ROWS, {
      answers: {
        "Host.attachFile": () => ({ attachment: null, problem: problem("attachmentMissing", "/code/spec.pdf") }),
      },
    });

    await app.dropFiles(COMPOSER, [SPEC_FILE]);
    await waitUntil(() => app.texts().includes(MISSING));
    await app.type(COMPOSER, "Read it");
    await app.submit(COMPOSER);

    await waitUntil(() => !app.texts().includes(MISSING));
  });

  test("what cleaning up could not remove is counted, and the person closes it", async () => {
    const copy = (id: string) => problem("attachmentRemove", `/code/attachments/${id}`, "disk is full");
    const { app } = await openSession(NO_ROWS, {
      answers: { "Host.keepAttachments": () => [copy("a1"), copy("a2"), copy("a3")] },
    });

    await waitUntil(() => app.texts().includes(OLD_COPIES));
    await app.press("role:button[Close]");

    await waitUntil(() => !app.texts().includes(OLD_COPIES));
  });

  test("a file that is added is said aloud", async () => {
    const said: string[] = [];
    const { app } = await openSession(NO_ROWS, {
      answers: { "Host.attachFile": keeping([]) },
      modules: { nsh: { announce: (text: string) => said.push(text) } },
    });

    await app.dropFiles(COMPOSER, [SPEC_FILE]);
    await waitUntil(() => app.layout(SPEC) !== null);

    expect(said).toContain("spec.pdf added to your message.");
  });

  test("a file that is taken out is said aloud", async () => {
    const said: string[] = [];
    const { app } = await openSession(NO_ROWS, {
      storage: { "draft.s1": message("Read both", [spec, brief]) },
      answers: { "Host.detach": () => null },
      modules: { nsh: { announce: (text: string) => said.push(text) } },
    });

    await app.press("role:button[Remove spec.pdf]");
    await waitUntil(() => app.layout(SPEC) === null);

    expect(said).toContain("spec.pdf removed from your message.");
  });

  test("a dropped link goes in where the cursor is, not at the end", async () => {
    const { app } = await openSession(NO_ROWS, {});

    // The link goes between the two spaces, where the cursor is after three steps back from the end.
    await app.type(COMPOSER, "Read  it");
    for (let step = 0; step < 3; step++) await app.keyboard.press("left");
    await app.dropFiles(COMPOSER, ["https://example.com/page"]);
    await app.waitUntil(() => app.value(COMPOSER) !== "Read  it");

    expect(app.value(COMPOSER)).toBe("Read https://example.com/page it");
  });
});
