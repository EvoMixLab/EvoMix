import { describe, expect, open, test } from "nsh/test";
import type { App, StubResponse } from "nsh/test";

const ADDRESS = "http://server.test:8080";
const PROTOCOL = { major: 1, minor: 0 };
const WORKING = { protocol: PROTOCOL, unreachable: [] };

type Answer = StubResponse | (() => StubResponse);

function start(health: Answer, address: string | null = ADDRESS, said?: string[]) {
  return open("../../App.tsx", {
    platform: "macos",
    clock: {},
    // Only a headless run can stand in for a module, so only the test that listens asks for it.
    modules: said && { nsh: { announce: (message: string) => said.push(message) } },
    storage: address === null ? {} : { "server.address": address },
    network: {
      [`GET ${ADDRESS}/health`]: health,
      "GET https://example.test/evomix/health": { body: WORKING, delay: 3_000 },
    },
  });
}

/** The text that says how the server is. */
function status(app: App) {
  return app.texts("id:server-status >> text:/./");
}

async function enter(app: App, address: string) {
  await app.clear("label:Server address");
  await app.type("label:Server address", address);
  await app.press("role:button[Save]");
}

describe("the state of the server", () => {
  const states: [string, StubResponse, ...string[]][] = [
    ["working", { body: WORKING }, "The server works."],
    [
      "without PostgreSQL",
      { status: 503, body: { protocol: PROTOCOL, unreachable: ["PostgreSQL"] } },
      "The server runs, but it cannot reach PostgreSQL.",
    ],
    [
      "without Redis",
      { status: 503, body: { protocol: PROTOCOL, unreachable: ["Redis"] } },
      "The server runs, but it cannot reach Redis.",
    ],
    [
      "without both",
      { status: 503, body: { protocol: PROTOCOL, unreachable: ["PostgreSQL", "Redis"] } },
      "The server runs, but it cannot reach PostgreSQL and Redis.",
    ],
    [
      "unreachable",
      { error: "Connection refused" },
      "The server cannot be reached.\nConnection refused",
    ],
    [
      "unreachable for the proxy in front of it",
      { status: 502, body: "<html></html>" },
      "The server cannot be reached.\nHTTP 502",
    ],
    [
      "newer",
      { body: { protocol: { major: 2, minor: 0 }, services: {} } },
      "The server uses a newer protocol. Update this app.",
    ],
    [
      "older",
      { body: { ...WORKING, protocol: { major: 0, minor: 9 } } },
      "The server uses an older protocol. Update the server.",
    ],
    [
      "something else",
      { status: 404, body: "<html></html>" },
      "This address belongs to something other than an EvoMix server.",
    ],
  ];
  for (const [name, answer, ...lines] of states) {
    test(name, async () => {
      const app = await start(answer);

      expect(status(app)).toEqual(lines);
    });
  }

  test("checking until the first answer", async () => {
    const app = await start({ body: WORKING, delay: 3_000 });

    expect(status(app)).toEqual(["Checking the server…"]);
    await app.clock!.runFor(3_100);
    expect(status(app)).toEqual(["The server works."]);
  });

  test("too slow when the answer takes more than 10 seconds", async () => {
    const app = await start({ body: WORKING, delay: 60_000 });

    await app.clock!.runFor(9_900);
    expect(status(app)).toEqual(["Checking the server…"]);
    await app.clock!.runFor(200);
    expect(status(app)).toEqual(["The server did not answer in time."]);
  });
});

describe("checking again", () => {
  test("the state follows the server while the app stays open", async () => {
    let answer: StubResponse = { body: WORKING };
    const app = await start(() => answer);

    answer = { error: "Connection refused" };
    await app.clock!.runFor(5_100);
    expect(status(app)).toEqual(["The server cannot be reached.\nConnection refused"]);
    answer = { body: WORKING };
    await app.clock!.runFor(5_100);
    expect(status(app)).toEqual(["The server works."]);
  });

  test("the last state stays on the screen until the next answer", async () => {
    let answer: StubResponse = { body: WORKING };
    const app = await start(() => answer);

    answer = { body: WORKING, delay: 3_000 };
    await app.clock!.runFor(6_000);
    expect(app.requests().length).toBe(2);
    expect(status(app)).toEqual(["The server works."]);
  });

  test("a window that cannot be seen does not ask", async () => {
    const app = await start({ body: WORKING });

    await app.setLifecycle("background");
    await app.clock!.runFor(60_000);
    expect(app.requests().length).toBe(1);
    expect(status(app)).toEqual(["The server works."]);
    await app.setLifecycle("active");
    expect(app.requests().length).toBe(2);
  });

  test("a window that was hidden for a moment asks at once and then waits again", async () => {
    const app = await start({ body: WORKING });

    await app.clock!.runFor(3_000);
    await app.setLifecycle("background");
    await app.setLifecycle("active");
    expect(app.requests().length).toBe(2);
    await app.clock!.runFor(4_000);
    expect(app.requests().length).toBe(2);
    await app.clock!.runFor(1_100);
    expect(app.requests().length).toBe(3);
  });
});

describe("screen readers", () => {
  test("hear each change of the state, and only the changes", async () => {
    const said: string[] = [];
    let answer: StubResponse = { body: WORKING };
    const app = await start(() => answer, ADDRESS, said);

    await app.clock!.runFor(5_100);
    expect(said).toEqual(["The server works."]);
    answer = { error: "Connection refused" };
    await app.clock!.runFor(5_100);
    await enter(app, "https://example.test/evomix");
    await app.clock!.runFor(3_100);

    expect(said).toEqual([
      "The server works.",
      "The server cannot be reached.\nConnection refused",
      "Checking the server…",
      "The server works.",
    ]);
  });
});

describe("the address of the server", () => {
  test("is asked for when there is none", async () => {
    const app = await start({ body: WORKING }, null);

    expect(status(app)).toEqual(["Enter the address of your EvoMix server."]);
    expect(app.requests()).toEqual([]);
  });

  test("is saved and used at once", async () => {
    const app = await start({ body: WORKING }, null);

    await enter(app, ` ${ADDRESS}/ `);
    expect(app.storage()).toEqual({ "server.address": ADDRESS });
    expect(app.value("label:Server address")).toBe(ADDRESS);
    expect(app.requests().map((request) => request.url)).toEqual([`${ADDRESS}/health`]);
    expect(status(app)).toEqual(["The server works."]);
  });

  test("is saved with the return key", async () => {
    const app = await start({ body: WORKING }, null);

    await app.type("label:Server address", ADDRESS);
    await app.submit("label:Server address");
    expect(status(app)).toEqual(["The server works."]);
  });

  test("can contain a folder, and starts over with checking when it changes", async () => {
    const app = await start({ body: WORKING });

    await enter(app, "https://example.test/evomix");
    expect(status(app)).toEqual(["Checking the server…"]);
    await app.clock!.runFor(3_100);
    expect(status(app)).toEqual(["The server works."]);
  });

  test("is refused when it is not a valid http address, and the old one stays", async () => {
    const app = await start({ body: WORKING });

    const refused = [
      "server.test:8080",
      "ftp://server.test",
      "http:server.test",
      "http:/server.test",
      "http://",
      "",
      "http://server.test:99999",
    ];
    for (const text of refused) {
      await enter(app, text);
      expect(app.texts("role:alert")).toEqual([
        "Enter a valid server address, such as http://127.0.0.1:8080.",
      ]);
    }
    expect(app.storage()).toEqual({ "server.address": ADDRESS });
    await enter(app, ADDRESS);
    expect(app.count("role:alert")).toBe(0);
  });

  test("is not used when the storage of the app is full", async () => {
    const app = await open("../../App.tsx", { storage: { other: "x".repeat(5 * 1024 * 1024) } });

    await enter(app, ADDRESS);
    expect(app.texts("role:alert")).toEqual([
      "The address was not saved. The app's storage is full.",
    ]);
    expect(status(app)).toEqual(["Enter the address of your EvoMix server."]);
  });
});
