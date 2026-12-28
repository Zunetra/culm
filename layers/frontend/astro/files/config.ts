const projectName = "{{project_name}}";

// Read from the environment rather than baked in at build time, so the same
// build can run in more than one place. PUBLIC_ is the prefix Astro exposes to
// the browser; anything without it stays on the server.
//
// The fallback is the project's own name, so an unset variable still renders
// something true rather than an empty heading.
export const appName: string = import.meta.env.PUBLIC_APP_NAME ?? projectName;

// Deliberately empty when unset. A default here would be a URL somebody ships
// to production without noticing, where an empty value is visible in the page.
export const apiBase: string = import.meta.env.PUBLIC_API_BASE ?? "";
