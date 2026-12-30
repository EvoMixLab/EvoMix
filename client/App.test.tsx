import { expect, open, test } from "nsh/test";
import manifest from "./nsh.json";
import { NO_HOST } from "./src/open-screens";

test("the page of the server shows the app version and the protocol version", async () => {
  const app = await open("./App.tsx", {
    platform: "macos",
    modules: { "evomix-native": NO_HOST },
  });
  await app.press("role:button[Server]");

  expect(app.texts()).toContain(`Version ${manifest.version}`);
  expect(app.texts()).toContain("Protocol 1.0");
});

test("the app does not start when nsh.json has no version", async () => {
  const appInfo = { id: null, name: null, version: null, build: null, development: true };

  await expect(open("./App.tsx", { modules: { nsh: { appInfo } } })).rejects.toThrow(
    'nsh.json does not set "version"',
  );
});
