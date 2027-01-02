import { ChevronDown } from "lucide";
import { Text, View } from "nsh";
import { t } from "nsh/i18n";
import type { Refusals } from "evomix-native";
import { Button } from "../ui/button";
import { Menu, MenuItem } from "../ui/menu";

/** What does not fit into one line wraps. */
export const ROW = "shrink-0 flex-row flex-wrap items-center justify-between gap-2 px-4 py-3";

/** What a person can do about a request, apart from writing a reason. */
export interface DecisionsProps {
  /** Undefined until the request has been read. */
  refusals?: Refusals;
  /** Whether the person can ask for a change, which is the only other way to refuse a plan. */
  isPlan: boolean;
  /** The name of the agent. */
  agent: string;
  /** What the button on the right says. */
  allow: string;
  /** Says what follows after a refusal. */
  hint?: string;
  /** Whether a press counts. */
  isOn: boolean;
  onAllow: () => void;
  onRefuse: () => void;
  onLetGoOn: () => void;
  onWriteReason: () => void;
  class?: string;
}

/** The ways to refuse on the left, and the yes on the right. */
export function Decisions(props: DecisionsProps) {
  return (
    <View class={`${ROW} ${props.class ?? ""}`}>
      <View class="flex-row items-center gap-1">
        <Button
          label={t("panel.refuse")}
          variant="outline"
          tooltip={props.hint}
          paused={!props.isOn}
          onPress={props.onRefuse}
        />
        <If when={!props.isPlan}>
          <MoreWays {...props} />
        </If>
      </View>
      <View class="flex-row flex-wrap items-center gap-2">
        <If when={props.isPlan && props.refusals?.withReason}>
          <Button
            label={t("panel.sayChange")}
            variant="outline"
            paused={!props.isOn}
            onPress={props.onWriteReason}
          />
        </If>
        <Text class="text-xs text-muted-foreground" accessibilityElementsHidden>
          {t("panel.allowKeys")}
        </Text>
        <Button label={props.allow} paused={!props.isOn} onPress={props.onAllow} />
      </View>
    </View>
  );
}

function MoreWays(props: DecisionsProps) {
  const hasReason = () => Boolean(props.refusals?.withReason);
  // Without an end of the turn, the plain refusal is the one that lets the agent go on.
  const canGoOn = () => Boolean(props.refusals?.goesOn && props.refusals.endsTurn);
  return (
    <If when={hasReason() || canGoOn()}>
      <Menu
        paused={!props.isOn}
        trigger={
          <Button
            label={t("panel.waysToRefuse")}
            icon={ChevronDown}
            iconOnly
            variant="outline"
            paused={!props.isOn}
          />
        }
      >
        <If when={hasReason()}>
          <MenuItem label={t("panel.withReason")} onSelect={props.onWriteReason} />
        </If>
        <If when={canGoOn()}>
          <MenuItem
            label={t("panel.letGoOn", { agent: props.agent })}
            onSelect={props.onLetGoOn}
          />
        </If>
      </Menu>
    </If>
  );
}
