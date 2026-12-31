import { Database } from "lucide";
import { announce, effect, Text, View } from "nsh";
import { TitleBar } from "nsh/base";
import { Application } from "nsh/desktop";
import { t } from "nsh/i18n";
import type { Problem } from "evomix-native";
import { shortPath } from "../format";
import { showInFinder } from "../reveal";
import { isOpening, openSessions } from "../store/sessions";
import { Button } from "../ui/button";
import { Icon } from "../ui/icon";

/** What else can go wrong while the sessions open. */
const KNOWN = ["inUse", "newer", "damaged"] as const;

/** Stands in the place of everything, because nothing works without the sessions. */
export function OpeningProblem(props: { problem: Problem }) {
  const code = () => KNOWN.find((known) => known === props.problem.code) ?? "database";
  const text = () => {
    const known = code();
    return known === "database" ? null : t(`opening.${known}.text`);
  };
  // Where the system has said nothing, the file is not what is wrong.
  const file = () => props.problem.reason && props.problem.path;
  const cause = () => {
    const path = file();
    return [path && shortPath(path), props.problem.reason].filter(Boolean).join("\n");
  };
  // Also when the same problem is still there after "Try Again".
  effect(() => announce(t(`opening.${code()}.title`)));
  return (
    <View class="flex-1 bg-background">
      <TitleBar class="h-12" />
      <View class="flex-1 items-center justify-center px-10 pb-12">
        <View class="w-full max-w-md items-center gap-4">
          <Icon icon={Database} class="size-8 tint-muted-foreground" />
          <View class="gap-1">
            <Text class="text-center text-lg font-semibold text-foreground">
              {t(`opening.${code()}.title`)}
            </Text>
            <If when={text()}>
              <Text class="text-center text-sm text-muted-foreground">{text()}</Text>
            </If>
          </View>
          <If when={cause()}>
            <Text class="select-text text-center font-mono text-xs text-muted-foreground">
              {cause()}
            </Text>
          </If>
          <View class="flex-row gap-2">
            <If
              when={file()}
              else={
                <Button
                  label={t("opening.quit")}
                  variant="outline"
                  onPress={() => Application.quit()}
                />
              }
            >
              {(path) => (
                <Button
                  label={t("finder.show")}
                  variant="outline"
                  onPress={() => void showInFinder(path())}
                />
              )}
            </If>
            {/* Only an update helps against a newer database. */}
            <If when={code() !== "newer"}>
              <Button
                label={t("opening.tryAgain")}
                loading={isOpening()}
                onPress={() => void openSessions()}
              />
            </If>
          </View>
        </View>
      </View>
    </View>
  );
}
