import { Text, View } from "nsh";
import { t } from "nsh/i18n";
import { serverAddress } from "../store/server-address";
import { ServerAddress } from "./ServerAddress";
import { ServerStatus } from "./ServerStatus";

export function ServerPanel() {
  return (
    <If when={serverAddress.state() === "ready"}>
      <View class="items-center gap-4">
        <ServerAddress address={serverAddress() ?? null} />
        <View class="items-center gap-1" accessibilityLiveRegion="polite" testID="server-status">
          <If
            when={serverAddress()}
            else={<Text class="text-foreground">{t("server.noAddress")}</Text>}
          >
            {(address) => (
              // A new address needs a new row. Otherwise it shows the state of the old one.
              <Each of={[address()]}>{(row) => <ServerStatus address={row()} />}</Each>
            )}
          </If>
        </View>
      </View>
    </If>
  );
}
