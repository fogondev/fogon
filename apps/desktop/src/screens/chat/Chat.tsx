import { useParams } from "react-router";
import { Placeholder } from "../Placeholder.tsx";

/** The Chief of Staff chat of one project. */
export function Chat() {
  const { project } = useParams();
  return <Placeholder title="Chat">Project {project}</Placeholder>;
}
