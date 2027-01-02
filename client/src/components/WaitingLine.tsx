import { ArrowRight, MessageCircleQuestionMark } from "lucide";
import { announce, effect, Text, View } from "nsh";
import { Button } from "nsh/base";
import { t } from "nsh/i18n";
import { formatCount } from "../format";
import { hasLasted } from "../patience";
import { openLongest, waiting, waitingElsewhere } from "../store/waiting";
import { whenFocusGoes } from "../ui/focus";
import { Icon } from "../ui/icon";
import { quick } from "../ui/motion";

const BOX = `min-h-8 flex-row items-center gap-2 rounded-md border border-warning/40 bg-warning/10 px-2 py-1 ${quick} hover:bg-warning/20 active:bg-warning/20 focus-visible:outline-2 focus-visible:outline-ring`;

/** Such as "2 sessions need an answer". */
function words() {
  const count = waitingElsewhere().length;
  const isOneOpen = waiting().length > count;
  if (count === 1) return isOneOpen ? t("sidebar.waiting.oneMore") : t("sidebar.waiting.one");
  const counted = { count: formatCount(count) };
  return isOneOpen ? t("sidebar.waiting.manyMore", counted) : t("sidebar.waiting.many", counted);
}

/** Says that other sessions need an answer, and leads to the one that has waited longest. */
export function WaitingLine() {
  // Who leaves a session that waits knows that it does.
  let known: readonly string[] = [];
  effect(() => {
    const hasBegun = waitingElsewhere().some(({ id }) => !known.includes(id));
    known = waiting().map(({ id }) => id);
    if (hasBegun) announce(words());
  });
  return (
    <If when={waitingElsewhere().length > 0}>
      <Line />
    </If>
  );
}

function Line() {
  const focus = whenFocusGoes();
  // The second click of a double click would lead to the next session.
  const isMeant = hasLasted(() => waitingElsewhere()[0]?.id);
  return (
    <View class="px-2 pb-2" {...focus}>
      <Button class={BOX} accessibilityLabel={words()} onPress={() => isMeant() && openLongest()}>
        <Icon icon={MessageCircleQuestionMark} class="size-4 tint-warning" />
        <Text class="flex-1 text-sm text-foreground">{words()}</Text>
        <Icon icon={ArrowRight} class="size-4 tint-muted-foreground" />
      </Button>
    </View>
  );
}
