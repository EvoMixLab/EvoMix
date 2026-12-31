/** The component gallery alone, for the tests of the controls. */
import { mount, View } from "nsh";
import { Window } from "nsh/desktop";
import { Gallery } from "./Gallery";

mount(() => (
  <Window id="main">
    <View class="flex-1 bg-background">
      <Gallery onBack={() => {}} />
    </View>
  </Window>
));
