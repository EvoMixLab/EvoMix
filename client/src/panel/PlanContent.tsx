import { t } from "nsh/i18n";
import type { Exact } from "evomix-native";
import { ExactBox } from "../ui/exact-box";
import { goesFromRight } from "../ui/exact-runs";
import { Markdown } from "../ui/markdown";
import { Line, Shown } from "./parts";

export interface PlanContentProps {
  text: Exact;
  /** Whether Markdown would leave out a part of it. */
  hidesParts: boolean;
  /** Reads what is missing. */
  onShowAll: () => void;
}

/** A plan as people read it, or as it was written if they would not see all of it otherwise. */
export function PlanContent(props: PlanContentProps) {
  const readable = () => {
    const { original } = props.text;
    return original === null || props.hidesParts || goesFromRight(original) ? null : original;
  };
  return (
    <If
      when={readable()}
      else={
        <>
          <Line>{t("panel.planAsWritten")}</Line>
          <Shown label={t("panel.plan")} text={props.text} onShowAll={props.onShowAll} />
        </>
      }
    >
      {(text) => (
        // The box says that none of it comes from EvoMix.
        <ExactBox label={t("panel.plan")} original={text()} hasMarks={false}>
          <Markdown text={text()} wraps />
        </ExactBox>
      )}
    </If>
  );
}
