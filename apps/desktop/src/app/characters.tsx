import { RoleCharacter } from "@fogon/brand";
import { StationCharacterProvider } from "@fogon/ui";
import type { ReactNode } from "react";

/**
 * Fills `@fogon/ui`'s character slot with the brigade's characters from `@fogon/brand`: every `StationAvatar`
 * below draws its station's character (ui sits below brand in the package graph, so the app joins them).
 */
export function BrigadeCharacters({ children }: { children: ReactNode }) {
  return <StationCharacterProvider character={RoleCharacter}>{children}</StationCharacterProvider>;
}
