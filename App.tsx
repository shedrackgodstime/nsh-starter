// The app shell / entry point (NSH convention: App.tsx beside nsh.json).
// Composition only: mount the root window and the first page. No page
// logic, no state of its own. (Unverified until `nsh check` on a CLI
// machine — see src/services/native.ts.)

import { mount, View } from "nsh";
import { Window } from "nsh/desktop";
import { Notes } from "./src/pages/Notes";
import { startNative } from "./src/services/native";

void startNative();

mount(() => (
  <Window id="main">
    <View class="flex-1 bg-background">
      <Notes />
    </View>
  </Window>
));
