import { Ellipsis } from "lucide";
import { Text, View } from "nsh";
import { TitleBar } from "nsh/base";
import { t } from "nsh/i18n";
import type { SessionSummary } from "evomix-native";
import { shortPath } from "../format";
import { showInFinder } from "../reveal";
import { askForTitle } from "../store/renaming";
import { canStop, stopAgent } from "../store/sessions";
import { Button } from "../ui/button";
import { Menu, MenuItem, MenuSeparator } from "../ui/menu";

/** What is open: its title, who works on it and where, and what else can be done with it. */
export function SessionHeader(props: { session: SessionSummary }) {
  const detail = () => {
    const { agent, model, folder } = props.session;
    return [t(`agents.${agent}`), model, shortPath(folder)].filter(Boolean).join(t("separator"));
  };
  const rename = () => {
    const { id } = props.session;
    // The dialog gives the focus back to what has it now, and that is an item that goes away.
    setTimeout(() => askForTitle(id));
  };
  return (
    <TitleBar class="h-14 border-b border-border">
      <View class="flex-1 flex-row items-center gap-4 px-6">
        <View class="flex-1">
          <Text class="truncate text-base font-semibold text-foreground">
            {props.session.title}
          </Text>
          <Text class="truncate text-xs text-muted-foreground">{detail()}</Text>
        </View>
        <Menu
          trigger={
            <Button
              label={t("session.more")}
              icon={Ellipsis}
              iconOnly
              variant="ghost"
              size="small"
            />
          }
        >
          <MenuItem
            label={t("finder.show")}
            onSelect={() => void showInFinder(props.session.folder)}
          />
          <MenuItem
            label={t("session.stopAgent")}
            disabled={!canStop(props.session)}
            onSelect={() => void stopAgent(props.session.id)}
          />
          <MenuSeparator />
          <MenuItem label={t("rename.ask")} onSelect={rename} />
        </Menu>
      </View>
    </TitleBar>
  );
}
