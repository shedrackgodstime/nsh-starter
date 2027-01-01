// Layer-3 proof test (runs only where the nsh CLI exists — GitHub
// Actions, see .github/workflows/layer3-nsh.yml): opens the real app
// headlessly, presses the Notes page's intent button, and observes the
// core snapshot arriving back in TSX through services/ mirrors.
// Written from NSH's traced test patterns (counter/tasks examples).

import { expect, open, test } from "nsh/test";

test("adds a starter note through the whole stack", async () => {
  const app = await open("./App.tsx");
  expect(app.texts()).toContain("Notes");
  await app.press("Add starter note");
  await app.waitFor("Starter note");
  expect(app.texts()).toContain("Written through the generic intent surface.");
});
