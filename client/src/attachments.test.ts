import { describe, expect, test } from "nsh/test";
import type { Attachment } from "evomix-native";
import { about, finderPaths, isPicture } from "./attachments";

const login: Attachment = {
  id: "7c9e",
  kind: "picture",
  name: "login.png",
  path: "/Users/ada/Desktop/login.png",
  size: 1_500_000,
  copy: "file:///data/attachments/7c9e/login.png",
};

describe("what an attachment says about itself", () => {
  test("a picture shows its ending and its size", () => {
    expect(about(login)).toBe("PNG, 1.5 MB");
  });

  test("a file shows its ending in capitals, and kilobytes below a megabyte", () => {
    const report: Attachment = { ...login, kind: "file", name: "report.pdf", size: 119_000, copy: null };
    expect(about(report)).toBe("PDF, 119 KB");
  });

  test("a name without an ending, or with one of more than five letters, is a File", () => {
    const notes: Attachment = { ...login, kind: "file", name: "notes", size: 2_000, copy: null };
    const long: Attachment = { ...notes, name: "a.abcdef" };
    expect(about(notes)).toBe("File, 2 KB");
    expect(about(long)).toBe("File, 2 KB");
  });

  test("a folder says that it is one", () => {
    const design: Attachment = { ...login, kind: "folder", name: "design", size: null, copy: null };
    expect(about(design)).toBe("Folder");
  });

  test("a size of gigabytes has one decimal place as well", () => {
    const film: Attachment = { ...login, kind: "file", name: "film.mov", size: 2_400_000_000, copy: null };
    expect(about(film)).toBe("MOV, 2.4 GB");
  });
});

describe("where the Finder can show an attachment", () => {
  test("the person's own file comes first, and the copy after it", () => {
    expect([...finderPaths(login)]).toEqual([
      "/Users/ada/Desktop/login.png",
      "/data/attachments/7c9e/login.png",
    ]);
  });

  test("an attachment without its own file shows its copy", () => {
    expect([...finderPaths({ ...login, path: null })]).toEqual(["/data/attachments/7c9e/login.png"]);
  });

  test("a copy address gives back the path it was made from", () => {
    const copy = "file:///Users/ada/Documents/%C3%9Cn%C3%AFcode%20%26%20spaces/a%20b.png";
    expect([...finderPaths({ ...login, path: null, copy })]).toEqual([
      "/Users/ada/Documents/Ünïcode & spaces/a b.png",
    ]);
  });

  test("a folder is shown by its own path", () => {
    const design: Attachment = { ...login, kind: "folder", path: "/Users/ada/design", copy: null };
    expect([...finderPaths(design)]).toEqual(["/Users/ada/design"]);
  });
});

describe("which attachments are pictures to show large", () => {
  test("only a picture with a copy is one", () => {
    expect(isPicture(login)).toBe(true);
    expect(isPicture({ ...login, copy: null })).toBe(false);
    expect(isPicture({ ...login, kind: "file", copy: null })).toBe(false);
  });
});
