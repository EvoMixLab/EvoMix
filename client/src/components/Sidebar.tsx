import { Server, SquarePen } from "lucide";
import { View } from "nsh";
import { TitleBar } from "nsh/base";
import type { TreeRef } from "nsh/base";
import { t } from "nsh/i18n";
import { today } from "../format";
import { takesLong } from "../patience";
import { isCovered } from "../store/requests";
import { areKnown, page, show } from "../store/sessions";
import { Button } from "../ui/button";
import { FocusHome, onceUncovered } from "../ui/focus";
import { List } from "../ui/list";
import { sessionLines } from "./session-lines";
import { WaitingLine } from "./WaitingLine";

/** Every session, and the ways to a new one and to the server. */
export function Sidebar() {
  const lines = sessionLines(today());
  const isSlow = takesLong(areKnown);
  let list: TreeRef | undefined;
  const soon = onceUncovered(isCovered);
  const empty = () => {
    if (areKnown()) return t("sidebar.empty");
    return isSlow() ? t("sidebar.opening") : "";
  };
  const selected = () => {
    const current = page();
    return current.name === "session" ? current.id : null;
  };
  return (
    <View class="w-72 border-r border-border bg-sidebar">
      <TitleBar class="h-12">
        <View class="flex-1 flex-row items-center justify-end px-2">
          <Button
            label={t("sidebar.newSession")}
            icon={SquarePen}
            iconOnly
            variant="ghost"
            size="small"
            onPress={() => show({ name: "new" })}
          />
        </View>
      </TitleBar>
      <FocusHome.Provider
        value={{ passOn: () => soon(() => list?.focus()), isLent: isCovered }}
      >
        <WaitingLine />
      </FocusHome.Provider>
      <List
        class="flex-1 px-1"
        label={t("sidebar.sessions")}
        items={lines()}
        selected={selected()}
        onSelect={(id) => show({ name: "session", id })}
        empty={empty()}
        listRef={(node) => (list = node)}
      />
      <View class="flex-row border-t border-border p-2">
        <Button
          label={t("sidebar.server")}
          icon={Server}
          variant="ghost"
          size="small"
          onPress={() => show({ name: "server" })}
        />
      </View>
    </View>
  );
}
