import { useParams } from "react-router";
import { Placeholder } from "../Placeholder.tsx";

/** The pass: one issue's delivery. */
export function Pass() {
  const { key } = useParams();
  return <Placeholder title="The pass">Issue {key}</Placeholder>;
}
