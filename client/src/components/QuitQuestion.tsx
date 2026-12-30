import { computed } from "nsh";
import { t } from "nsh/i18n";
import type { Loss, Question } from "../store/quitting";
import { Button } from "../ui/button";
import { Dialog } from "../ui/dialog";

export interface QuitQuestionProps {
  /** Without one, the question is closed. */
  asked: Question | null;
  onAnswer: (isYes: boolean) => void;
}

/** Asks before something gets lost. It stays open until EvoMix quits. */
export function QuitQuestion(props: QuitQuestionProps) {
  // While the dialog fades away it still says what it was about.
  const shown = computed<Question | null>((last) => props.asked ?? last ?? null);
  const words = () => wordsAbout(shown()?.loss ?? { of: "text" });
  const isLeaving = () => Boolean(shown()?.isLeaving);
  const hasFailed = () => shown()?.loss.of === "host";
  const yes = () => (isLeaving() ? words().leaving : words().yes);
  return (
    <Dialog
      open={props.asked !== null}
      onOpenChange={(isOpen) => {
        if (!isOpen) props.onAnswer(false);
      }}
      title={words().title}
      description={words().text}
      busy={isLeaving() || hasFailed()}
      actions={
        <>
          <If when={!hasFailed()}>
            <Button
              label={t("quit.cancel")}
              variant="outline"
              disabled={isLeaving()}
              onPress={() => props.onAnswer(false)}
            />
          </If>
          <Button label={yes()} loading={isLeaving()} onPress={() => props.onAnswer(true)} />
        </>
      }
    />
  );
}

/** The words of the question. `leaving` stands on its button after a yes. */
function wordsAbout(loss: Loss) {
  if (loss.of === "host") {
    const quit = t("opening.quit");
    const text = loss.problem.reason ?? undefined;
    return { title: t("quit.hostFailed"), text, yes: quit, leaving: quit };
  }
  if (loss.of === "text") {
    const quit = t("quit.anyway");
    return { title: t("quit.textLost"), text: t("quit.noRoom"), yes: quit, leaving: quit };
  }
  const { agents: count } = loss;
  const many = () => (count === 2 ? t("quit.two") : t("quit.many", { count }));
  return {
    title: count === 1 ? t("quit.one") : many(),
    text: t(count === 1 ? "quit.oneStops" : "quit.allStop"),
    yes: t("quit.stop"),
    leaving: t("quit.stopping"),
  };
}
