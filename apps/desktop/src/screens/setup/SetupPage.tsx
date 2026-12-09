import { PageTitle } from "@fogon/ui";
import { SetupChecks } from "./SetupChecks.tsx";

/** The `/setup` route: the kitchen checks outside setup mode. */
export function SetupPage() {
  return (
    <main className="mx-auto flex max-w-2xl flex-col gap-6 p-8">
      <PageTitle>Kitchen checks</PageTitle>
      <SetupChecks setupMode={false} />
    </main>
  );
}
