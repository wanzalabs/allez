import type { Project } from "@/lib/session";

/** Which project this is, and whether its viewers are real. */
export function ProjectName({ project }: { project: Project }) {
  return (
    <span className="project">
      <span title={project.name}>{project.name}</span>
      <span className={`env ${project.environment}`}>{project.environment === "production" ? "Production" : "Development"}</span>
    </span>
  );
}
