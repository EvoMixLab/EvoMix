import { Text, View } from "nsh";
import { TitleBar } from "nsh/base";
import { t } from "nsh/i18n";

/** Where a person writes what an agent should do. */
export function NewSession() {
  return (
    <View class="flex-1">
      <TitleBar class="h-12" />
      <View class="flex-1 items-center justify-center px-10 pb-12">
        <View class="w-full max-w-2xl gap-4">
          <Text class="text-center text-xl font-semibold text-foreground">
            {t("newSession.title")}
          </Text>
        </View>
      </View>
    </View>
  );
}
