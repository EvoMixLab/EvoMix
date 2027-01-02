import { View } from "nsh";
import { t } from "nsh/i18n";
import type { Offer, OpenRequest } from "evomix-native";
import type { Asked } from "../store/requests";
import { Checkbox } from "../ui/checkbox";
import { ExactBox } from "../ui/exact-box";
import { MarkedText } from "../ui/exact-text";
import { flow } from "./names";
import { offerLimits, offerText } from "./offer-text";

export interface OffersProps {
  asked: Asked;
  request: OpenRequest;
  /** The name of the agent. */
  agent: string;
  /** The folder of the session. */
  folder: string;
  /** Whether a press counts. */
  isOn: boolean;
}

/** What the person can allow for the rest of the session. Nothing is checked at first. */
export function Offers(props: OffersProps) {
  return (
    <View class={props.isOn ? "gap-2" : "gap-2 opacity-60"}>
      <Each of={props.request.offers} key="index">
        {(offer, place) => (
          <Checkbox
            label={offerText(offer(), props.request, props.agent, props.folder)}
            details={[offerLimits(offer(), props.request, props.agent)]}
            checked={props.asked.checked().includes(place())}
            onChange={(isChecked) => {
              if (props.isOn) props.asked.check(place(), isChecked);
            }}
          >
            {offer().kind === "rules" ? <Rules offer={offer()} /> : undefined}
          </Checkbox>
        )}
      </Each>
    </View>
  );
}

function Rules(props: { offer: Offer }) {
  return (
    <ExactBox
      label={t("offer.ruleTexts")}
      hasMarks={props.offer.texts.some(({ hasMarks }) => hasMarks)}
    >
      <Each of={props.offer.texts} key="index">
        {(rule) => <MarkedText pieces={flow(rule())} />}
      </Each>
    </ExactBox>
  );
}
