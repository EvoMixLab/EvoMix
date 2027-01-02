import { expect, test } from "nsh/test";
import { exact } from "../requests-for-tests";
import { spokenText } from "../ui/exact-runs";
import { pathPieces } from "./file-text";

test("the path of a file is short in the folder of the session, and whole elsewhere", () => {
  for (const [path, shown] of [
    ["/code/web-shop/src/a.ts", "src/a.ts"],
    ["/code/web-shop-old/a.ts", "/code/web-shop-old/a.ts"],
    ["/code/web-shop/", "/code/web-shop/"],
    ["/etc/hosts", "/etc/hosts"],
  ] as const) {
    expect(spokenText(pathPieces(exact(path), "/code/web-shop"))).toBe(shown);
  }
});
