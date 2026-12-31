import { View } from "nsh";
import type { SessionSummary } from "evomix-native";
import { SessionHeader } from "../components/SessionHeader";

/** What was said and done in one session. */
export function Conversation(props: { session: SessionSummary }) {
  return (
    <View class="flex-1">
      <SessionHeader session={props.session} />
    </View>
  );
}
