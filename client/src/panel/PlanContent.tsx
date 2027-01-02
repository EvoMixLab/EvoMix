import { t } from "nsh/i18n";
import type { Exact } from "evomix-native";
import { ExactBox } from "../ui/exact-box";
import { goesFromRight } from "../ui/exact-runs";
import { Markdown } from "../ui/markdown";
import { Line, Shown } from "./parts";

export interface PlanContentProps {
  text: Exact;
  /** The same as Markdown, if that hides and changes nothing of it. */
  markdown: string | null;
  /** Reads what is missing. */
  onShowAll: () => void;
}

/** A plan as people read it, or as it was written if they would not see all of it otherwise. */
export function PlanContent(props: PlanContentProps) {
  const readable = () => {
    const { original } = props.text;
    return original === null || goesFromRight(original) ? null : props.markdown;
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
      {(markdown) => (
        // The box says that none of it comes from EvoMix.
        <ExactBox label={t("panel.plan")} original={props.text.original} hasMarks={false}>
          <Markdown text={markdown()} wraps />
        </ExactBox>
      )}
    </If>
  );
}
