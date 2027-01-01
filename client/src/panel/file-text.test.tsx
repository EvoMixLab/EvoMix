import { describe, expect, test } from "nsh/test";
import { exact } from "../requests-for-tests";
import { isOutside } from "./file-text";

describe("a path", () => {
  test("is in the folder of the session, whatever the letters of the folder are", () => {
    for (const folder of ["/code/web-shop", "/code/חנות"]) {
      expect(isOutside(exact(`${folder}/src/a.ts`), folder)).toBe(false);
      expect(isOutside(exact(`${folder}-old/a.ts`), folder)).toBe(true);
    }
  });

  test("whose middle is missing could lead anywhere", () => {
    const cut = exact("/code/web-shop/src", { missing: 118_500, original: null });

    expect(isOutside(cut, "/code/web-shop")).toBe(true);
  });
});
