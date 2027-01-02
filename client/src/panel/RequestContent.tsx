import { Text, View } from "nsh";
import { t } from "nsh/i18n";
import type { AgentKind, OpenRequest } from "evomix-native";
import { ShowAll } from "../ui/exact-text";
import { Warning } from "../ui/warning";
import { AboutContent } from "./AboutContent";
import { FileContent } from "./FileContent";
import {
  asker,
  circumstances,
  detailText,
  hasGap,
  hasHidden,
  longNames,
  rightText,
  unsaidRights,
} from "./panel-text";
import { Line, Named, says, Words } from "./parts";

export interface RequestContentProps {
  request: OpenRequest;
  agent: AgentKind;
  /** The folder of the session. */
  folder: string;
  /** Reads what is missing in texts that are too long. */
  onShowAll: () => void;
}

/** The names in the line that says where and how the agent does it. */
const placeNames = ({ target, protocol, folder, shell }: OpenRequest) =>
  [target, protocol, folder, shell];

/** Everything that a person has to know before they decide. */
export function RequestContent(props: RequestContentProps) {
  const agent = () => t(`agents.${props.agent}`);
  return (
    <View class="gap-2.5">
      <Each of={longNames(props.request)} key="index">
        {(name) => <Words>{name()}</Words>}
      </Each>
      <If when={props.request.reason}>
        {(reason) => <Words>{says(asker(props.request, agent()), reason())}</Words>}
      </If>
      <AboutContent {...props} />
      <Each of={props.request.files} key="index">
        {(file) => (
          <FileContent file={file()} folder={props.folder} onShowAll={props.onShowAll} />
        )}
      </Each>
      <If when={circumstances(props.request)}>
        {(words) => (
          <Named names={placeNames(props.request)}>
            <Line>{words()}</Line>
          </Named>
        )}
      </If>
      <If when={unsaidRights(props.request, props.agent)}>
        {(words) => <Line>{words()}</Line>}
      </If>
      <Each of={props.request.rights} key="index">
        {(right) => (
          <Named names={[right().name]}>
            <Text class="text-sm text-foreground">{rightText(right())}</Text>
          </Named>
        )}
      </Each>
      <If when={props.request.topic === "rights"}>
        <Line>{t("panel.untilDone", { agent: agent() })}</Line>
      </If>
      <Each of={props.request.details} key="index">
        {(detail) => (
          <If when={detailText(detail())}>
            {(words) => <Words>{words()}</Words>}
          </If>
        )}
      </Each>
      <If when={hasHidden(props.request)}>
        <Warning message={t("ui.hasHidden")} />
      </If>
      <If when={hasGap(props.request)}>
        <ShowAll message={t("panel.tooLong")} onPress={props.onShowAll} />
      </If>
    </View>
  );
}
