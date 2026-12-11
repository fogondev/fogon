import { PerspectiveCharacter } from "@fogon/brand";
import { PerspectiveCharacterProvider } from "@fogon/ui";
import type { ReactNode } from "react";

/**
 * Fills `@fogon/ui`'s character slot with the perspective characters from `@fogon/brand`: every `PerspectiveAvatar`
 * below draws its perspective's character (ui sits below brand in the package graph, so the app joins them).
 */
export function PerspectiveCharacters({ children }: { children: ReactNode }) {
  return (
    <PerspectiveCharacterProvider character={PerspectiveCharacter}>
      {children}
    </PerspectiveCharacterProvider>
  );
}
