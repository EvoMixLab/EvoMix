import { appInfo, Text, View } from "nsh";
import { TitleBar } from "nsh/base";
import { t } from "nsh/i18n";
import { Protocol } from "evomix-native";
import { ServerPanel } from "../components/ServerPanel";
import { show } from "../store/sessions";
import { Button } from "../ui/button";

const { version, development } = appInfo();
if (version === null) {
  throw new Error('nsh.json does not set "version"');
}
const appVersion = () => t("versions.app", { version });

/** The server that connects this computer with others, and what this app is. */
export function Server() {
  return (
    <View class="flex-1">
      <TitleBar class="h-12" />
      <View class="flex-1 items-center justify-center gap-8 pb-12">
        <ServerPanel />
        <View class="items-center gap-1">
          <Text class="text-muted-foreground">{appVersion()}</Text>
          <Text class="text-muted-foreground">
            {t("versions.protocol", { version: Protocol.version() })}
          </Text>
          <If when={development}>
            <Button
              label={t("gallery.open")}
              variant="ghost"
              size="small"
              onPress={() => show({ name: "gallery" })}
            />
          </If>
        </View>
      </View>
    </View>
  );
}
