import { t } from "nsh/i18n";
import type { Offer, OpenRequest } from "evomix-native";
import { folderName, formatCount, listAll, named, quoted, shortPath } from "../format";
import { hostName, plain, shortName } from "./names";

/** What the person can allow for the session, which has this folder. */
export function offerText(
  { kind, texts }: Offer,
  request: OpenRequest,
  agent: string,
  folder: string,
): string {
  const { address, tool, server } = request;
  switch (kind) {
    case "sameFiles": {
      const count = placesOf(request);
      return count > 1 ? t("offer.sameFiles", { count: formatCount(count) }) : t("offer.sameFile");
    }
    case "sameAddress":
      return t("offer.sameAddress", { address: address ? named(hostName(address)) : "" });
    case "sameTool": {
      const name = tool ? quoted(shortName(tool)) : "";
      if (!server) return t("offer.sameTool", { tool: name });
      return t("offer.serverTool", { tool: name, server: quoted(shortName(server)) });
    }
    case "rules":
      return texts.length > 1
        ? t("offer.rules", { count: formatCount(texts.length) })
        : t("offer.rule");
    case "fileChanges": {
      if (texts.length === 0) return t("offer.allFileChanges");
      const name = (path: string) => named(path === folder ? folderName(path) : shortPath(path));
      return t("offer.fileChanges", { folders: listAll(texts.map((text) => name(plain(text)))) });
    }
    case "folders":
      return t("offer.folders", {
        agent,
        folders: listAll(texts.map((text) => named(shortPath(plain(text))))),
      });
    default:
      return t(`offer.${kind}`);
  }
}

/** A moved file has two places, and two changes of one file are one. */
function placesOf({ files }: OpenRequest): number {
  const places = files.flatMap(({ path, to }) => (to ? [path, to] : [path]));
  return new Set(places.map(plain)).size;
}

/** How far it goes, and how long it lasts. */
export function offerLimits(offer: Offer, request: OpenRequest, agent: string): string {
  const limits = [
    reach(offer, request),
    request.onlySubagent ? t("offer.onlySubagent") : "",
    t("offer.until", { agent }),
  ];
  return limits.filter(Boolean).join(" ");
}

function reach({ kind, texts, commands }: Offer, { protocol, offers }: OpenRequest): string {
  switch (kind) {
    case "sameCommand":
      return texts.length > 0 ? t("offer.onlyFolder") : t("offer.anyFolder");
    case "sameAddress":
      return protocol
        ? t("offer.samePort", { protocol: named(shortName(protocol)) })
        : t("offer.sameSite");
    case "sameTool":
      return t("offer.anyInput");
    case "rules":
      // A star can also be in the middle that is missing.
      return texts.some(({ original }) => original?.includes("*") ?? true) ? t("offer.star") : "";
    case "fileChanges": {
      const names = listAll(commands.map((command) => named(plain(command))));
      return names ? t("offer.commands", { commands: names }) : t("offer.protected");
    }
    case "folders":
      return offers.some((other) => other.kind === "fileChanges") ? t("offer.withChanges") : "";
    default:
      return "";
  }
}
