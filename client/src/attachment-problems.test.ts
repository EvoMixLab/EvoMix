import { describe, expect, test } from "nsh/test";
import type { Problem } from "evomix-native";
import { NOT_SAVED_AS_FILE, noticeFor, sweepNoticeFor, titleOf } from "./attachment-problems";

const problem = (code: Problem["code"], fields: Partial<Problem> = {}): Problem => ({
  code,
  path: null,
  reason: null,
  repository: null,
  attachment: null,
  ...fields,
});

const NO_NAME = () => undefined;
const NAMES = (id: string) => (id === "a1" ? "spec.pdf" : undefined);

describe("the sentence of a problem with a file", () => {
  test("a file that is no longer there is named, and it says what to do", () => {
    const found = problem("attachmentMissing", { path: "/code/spec.pdf" });
    expect(titleOf(found, NO_NAME)).toBe(
      '"spec.pdf" is no longer there. Put it back, or take it out of your message.',
    );
  });

  test("a file that cannot be opened says why, after the sentence", () => {
    const found = problem("attachmentAccess", { path: "/code/spec.pdf", reason: "permission denied" });
    expect(titleOf(found, NO_NAME)).toBe('EvoMix cannot open "spec.pdf". permission denied');
  });

  test("a file on a disk that does not answer asks to try again", () => {
    const found = problem("attachmentSlow", { path: "/code/spec.pdf" });
    expect(titleOf(found, NO_NAME)).toBe(
      'EvoMix cannot open "spec.pdf" yet. It is still being downloaded, or its disk does not answer. Try again in a moment.',
    );
  });

  test("a socket is refused with what can be attached", () => {
    const found = problem("attachmentKind", { path: "/run/docker.sock" });
    expect(titleOf(found, NO_NAME)).toBe(
      'EvoMix cannot attach "docker.sock". Files and folders can be attached, but not the whole disk.',
    );
  });

  test("a name that an agent cannot take is refused with what to do", () => {
    const found = problem("attachmentName", { path: "/code/spec.pdf" });
    expect(titleOf(found, NO_NAME)).toBe(
      'An agent cannot open "spec.pdf" by its name. Its name, or that of a folder around it, has a line break or another character that cannot be passed on. Rename it, and then add it again.',
    );
  });

  test("a picture that is too large names the limits of pictures", () => {
    const found = problem("attachmentLarge", { path: "/code/poster.png" });
    expect(titleOf(found, NO_NAME)).toBe(
      '"poster.png" is too large. EvoMix takes pictures of up to 50 MB and 120 megapixels.',
    );
  });

  test("data that is too large asks for it to be saved as a file first", () => {
    const found = problem("attachmentLarge", { path: "video.mov", reason: NOT_SAVED_AS_FILE });
    expect(titleOf(found, NO_NAME)).toBe(
      '"video.mov" is too large. Save it as a file first, and then add the file.',
    );
  });

  test("a damaged picture may be damaged", () => {
    const found = problem("attachmentDamaged", { path: "/code/photo.heic" });
    expect(titleOf(found, NO_NAME)).toBe('EvoMix cannot read the picture "photo.heic". It may be damaged.');
  });

  test("too many attachments say how many a message can have", () => {
    const found = problem("attachmentCount");
    expect(titleOf(found, NO_NAME)).toBe(
      "A message can have 50 attachments. Send the rest in another message, or attach their folder.",
    );
  });

  test("pictures that are too large together say how many they can be", () => {
    const found = problem("attachmentTotal");
    expect(titleOf(found, NO_NAME)).toBe(
      "These pictures are too large for one message. Together they can have 100 MB. Send them in several messages.",
    );
  });

  test("a copy that cannot be kept says why", () => {
    const found = problem("attachmentStore", { path: "/code/photo.jpg", reason: "no space left" });
    expect(titleOf(found, NO_NAME)).toBe('EvoMix could not keep "photo.jpg". no space left');
  });

  test("a folder of copies that is a link says what to do", () => {
    const found = problem("attachmentLink", { path: "/code/photo.jpg" });
    expect(titleOf(found, NO_NAME)).toBe(
      'EvoMix could not keep "photo.jpg". The folder of the copies is a link, and EvoMix does not change what a link points to. Put the folder itself in the place of the link, and add the picture again.',
    );
  });

  test("a copy that is removed after its file was taken out says it is no longer in the message", () => {
    const found = problem("attachmentRemove", { attachment: "a1", reason: "disk is full" });
    expect(titleOf(found, NAMES)).toBe(
      'EvoMix could not remove its copy of "spec.pdf". It is no longer in your message. disk is full',
    );
  });

  test("a file the dialog could not open is named without a file", () => {
    const found = problem("attachmentAccess", { reason: "no dialog" });
    expect(titleOf(found, NO_NAME)).toBe("EvoMix cannot open the files you chose. no dialog");
  });

  test("a file that macOS refuses says where to allow EvoMix to use it", () => {
    const found = problem("attachmentAccess", { path: "/code/spec.pdf" });
    expect(titleOf(found, NO_NAME)).toBe(
      'EvoMix cannot open "spec.pdf". Allow EvoMix to use it in System Settings > Privacy & Security > Files and Folders.',
    );
  });

  test("hidden and reversing characters are left out of a name", () => {
    const found = problem("attachmentMissing", { path: "/code/spe\u202Ec.pdf\n" });
    expect(titleOf(found, NO_NAME)).toBe(
      '"spec.pdf" is no longer there. Put it back, or take it out of your message.',
    );
  });
});

describe("the notice of several problems with files", () => {
  test("two problems get a title with their number, and each sentence under it", () => {
    const missing = problem("attachmentMissing", { path: "/code/spec.pdf" });
    const count = problem("attachmentCount");
    expect(noticeFor([missing, count], NO_NAME)).toEqual({
      title: "2 attachments were not added.",
      text: [
        '"spec.pdf" is no longer there. Put it back, or take it out of your message.',
        "A message can have 50 attachments. Send the rest in another message, or attach their folder.",
      ].join("\n"),
    });
  });

  test("one problem is its own title", () => {
    const count = problem("attachmentCount");
    expect(noticeFor([count], NO_NAME)).toEqual({
      title: "A message can have 50 attachments. Send the rest in another message, or attach their folder.",
    });
  });
});

describe("the notice of cleaning up", () => {
  test("copies that could not be removed are counted, and the first reason follows", () => {
    const copy = (id: string) => problem("attachmentRemove", { path: `/code/attachments/${id}`, reason: "disk is full" });
    expect(sweepNoticeFor([copy("a1"), copy("a2"), copy("a3")])).toEqual({
      title: "EvoMix could not remove 3 old copies.",
      text: "disk is full",
    });
  });

  test("one copy that could not be removed is counted in the singular", () => {
    const copy = problem("attachmentRemove", { path: "/code/attachments/a1", reason: "disk is full" });
    expect(sweepNoticeFor([copy])).toEqual({
      title: "EvoMix could not remove 1 old copy.",
      text: "disk is full",
    });
  });

  test("when the folder of copies cannot be looked at, only that shows", () => {
    const leftovers = problem("attachmentLeftovers", { reason: "the folder is a link" });
    const copy = problem("attachmentRemove", { path: "/code/attachments/a1", reason: "disk is full" });
    expect(sweepNoticeFor([copy, leftovers])).toEqual({
      title: "EvoMix could not look for old copies.",
      text: "the folder is a link",
    });
  });
});
