import { Ellipsis } from "lucide";
import { Text, View } from "nsh";
import { TitleBar } from "nsh/base";
import { t } from "nsh/i18n";
import type { SessionSummary } from "evomix-native";
import { shortPath } from "../format";
import { showInFinder } from "../reveal";
import { isAtWork, isStopping, stopAgent } from "../store/sessions";
import { Button } from "../ui/button";
import { Menu, MenuItem } from "../ui/menu";

/** What is open: its title, who works on it and where, and what else can be done with it. */
export function SessionHeader(props: { session: SessionSummary }) {
  const detail = () => {
    const { agent, model, folder } = props.session;
    return [t(`agents.${agent}`), model, shortPath(folder)].filter(Boolean).join(t("separator"));
  };
  // An agent can be stopped from the first moment, also before its program runs.
  const canStop = () => {
    const { id, running, state } = props.session;
    return (running || isAtWork(state)) && !isStopping(id);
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
            disabled={!canStop()}
            onSelect={() => void stopAgent(props.session.id)}
          />
        </Menu>
      </View>
    </TitleBar>
  );
}
