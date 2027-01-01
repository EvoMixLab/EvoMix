import { View } from "nsh";
import type { OpenRequest } from "evomix-native";
import type { Asked } from "../store/requests";
import { Checkbox } from "../ui/checkbox";
import { offerLimits, offerText } from "./panel-text";

export interface OffersProps {
  asked: Asked;
  request: OpenRequest;
  /** The name of the agent. */
  agent: string;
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
            label={offerText(offer(), props.request)}
            details={[offerLimits(offer(), props.request, props.agent)]}
            checked={props.asked.checked().includes(place())}
            onChange={(isChecked) => {
              if (props.isOn) props.asked.check(place(), isChecked);
            }}
          />
        )}
      </Each>
    </View>
  );
}
