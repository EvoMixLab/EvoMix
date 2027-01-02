import {
  Cable,
  ChevronLeft,
  ChevronRight,
  FileMinus2,
  FileOutput,
  FilePenLine,
  FilePlus2,
  FileSearch,
  Globe,
  Keyboard,
  ListChecks,
  Maximize2,
  Minimize2,
  Plug,
  ShieldQuestionMark,
  SquareTerminal,
  Terminal,
} from "lucide";
import type { IconNode } from "lucide";
import { Text, View } from "nsh";
import type { ViewRef } from "nsh";
import { t } from "nsh/i18n";
import type { RequestTopic } from "evomix-native";
import { formatCount } from "../format";
import { Button } from "../ui/button";
import { whenFocusGoes } from "../ui/focus";
import { Icon } from "../ui/icon";

const ICONS: Partial<Record<RequestTopic, IconNode>> = {
  create: FilePlus2,
  change: FilePenLine,
  delete: FileMinus2,
  move: FileOutput,
  input: Keyboard,
  read: FileSearch,
  fetch: Globe,
  connect: Cable,
  tool: Plug,
  rights: ShieldQuestionMark,
  plan: ListChecks,
  terminal: SquareTerminal,
};

export interface PanelHeadProps {
  topic?: RequestTopic;
  title: string;
  /** Gets the title, which can have the keyboard focus. */
  titleRef: (title: ViewRef) => void;
  /** The place among the open requests, from 1. */
  place: number;
  count: number;
  isLarge: boolean;
  onGo: (step: 1 | -1) => void;
  onResize: () => void;
}

/** Says what is asked, and leads to the other requests. */
export function PanelHead(props: PanelHeadProps) {
  const resize = () => (props.isLarge ? t("panel.smaller") : t("panel.larger"));
  return (
    <View class="shrink-0 flex-row items-center gap-2 px-4 pb-1 pt-3">
      <Icon icon={(props.topic && ICONS[props.topic]) ?? Terminal} class="size-4 tint-warning" />
      <View
        ref={props.titleRef}
        class="min-w-0 flex-1 rounded-sm focus-visible:outline-2 focus-visible:outline-ring"
        role="header"
        accessibilityLabel={props.title}
        focusable
      >
        <Text class="text-base font-semibold text-foreground">{props.title}</Text>
      </View>
      <If when={props.count > 1}>
        <Places place={props.place} count={props.count} onGo={props.onGo} />
      </If>
      <Button
        label={resize()}
        icon={props.isLarge ? Minimize2 : Maximize2}
        iconOnly
        variant="ghost"
        size="small"
        onPress={props.onResize}
      />
    </View>
  );
}

type PlacesProps = Pick<PanelHeadProps, "place" | "count" | "onGo">;

/** Such as "2 of 3", between the ways to the one before and the one after. */
function Places(props: PlacesProps) {
  const position = () =>
    t("panel.position", { number: formatCount(props.place), count: formatCount(props.count) });
  return (
    <View class="flex-row items-center gap-1">
      <Step
        label={t("panel.previous")}
        icon={ChevronLeft}
        isOff={props.place <= 1}
        onPress={() => props.onGo(-1)}
      />
      <Text class="text-xs text-muted-foreground">{position()}</Text>
      <Step
        label={t("panel.next")}
        icon={ChevronRight}
        isOff={props.place >= props.count}
        onPress={() => props.onGo(1)}
      />
    </View>
  );
}

interface StepProps {
  label: string;
  icon: IconNode;
  /** There is no request that way. */
  isOff: boolean;
  onPress: () => void;
}

function Step(props: StepProps) {
  const focus = whenFocusGoes({ isOff: () => props.isOff });
  return (
    <View {...focus}>
      <Button
        label={props.label}
        icon={props.icon}
        iconOnly
        variant="ghost"
        size="small"
        disabled={props.isOff}
        onPress={props.onPress}
      />
    </View>
  );
}
