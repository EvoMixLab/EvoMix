/** The inline difference alone, for its test: a change, a gap, a hidden character and a missing line break. */
import { mount, View } from "nsh";
import { Window } from "nsh/desktop";
import { Difference } from "./difference";

const PATCH = [
  "diff --git a/notes.txt b/notes.txt",
  "--- a/notes.txt",
  "+++ b/notes.txt",
  "@@ -1,3 +1,3 @@",
  " first",
  "-second",
  "+second changed",
  " third",
  "@@ -14,2 +14,2 @@",
  " fourteen",
  "-fifteen",
  "+fifteen with a \u202e mark",
  "\\ No newline at end of file",
  "",
].join("\n");

mount(() => (
  <Window id="main">
    <View class="flex-1 bg-background">
      <Difference class="flex-1" label="Changes to notes.txt" patch={PATCH} />
    </View>
  </Window>
));
