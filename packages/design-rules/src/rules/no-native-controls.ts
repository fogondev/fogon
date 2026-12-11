import { findTags, type Rule, stripComments, type Violation } from "../scan.ts";

/** The shared control for each native one. */
const SHARED: Readonly<Record<string, string>> = {
  button: "Button or IconButton",
  input: "Input, SearchInput or DateRangePicker",
  textarea: "Textarea",
};

/** Rule 14: controls outside `packages/ui` are the shared ones, which carry sizes, focus and both themes. */
export const noNativeControls: Rule = {
  name: "no-native-controls",
  check(files) {
    const violations: Violation[] = [];
    for (const file of files) {
      if (file.path.startsWith("packages/ui/")) {
        continue;
      }
      for (const tag of findTags(stripComments(file.text))) {
        const shared = SHARED[tag.name];
        if (shared !== undefined) {
          violations.push({
            rule: "no-native-controls",
            path: file.path,
            line: tag.line,
            message: `Native <${tag.name}> found: use ${shared} from @fogon/ui; a control it does not have yet goes into @fogon/ui with a test and a gallery fixture.`,
          });
        }
      }
    }
    return violations;
  },
};
