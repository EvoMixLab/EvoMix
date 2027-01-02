import { Text, View } from "nsh";
import { t } from "nsh/i18n";
import { ExactBox } from "./exact-box";
import { GappedPieces, isMarked } from "./exact-text";
import type { GappedPiecesProps } from "./exact-text";

export interface ExactField extends GappedPiecesProps {
  name: string;
}

export interface ExactFieldsProps {
  /** Names them for screen readers. */
  label: string;
  fields: readonly ExactField[];
}

/** The fields that a tool gets, each with its name. */
export function ExactFields(props: ExactFieldsProps) {
  return (
    <ExactBox label={props.label} hasMarks={props.fields.some(isMarked)}>
      <Each of={props.fields} key="index">
        {(field) => (
          <View class="flex-row gap-3">
            <Text class="w-24 text-sm text-muted-foreground">{field().name}</Text>
            <View class="flex-1 gap-2">
              <If
                when={field().pieces.length > 0 || field().gap}
                else={<Text class="text-sm text-muted-foreground">{t("ui.empty")}</Text>}
              >
                <GappedPieces pieces={field().pieces} gap={field().gap} />
              </If>
            </View>
          </View>
        )}
      </Each>
    </ExactBox>
  );
}
