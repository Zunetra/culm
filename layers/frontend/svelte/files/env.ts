import { defineEnvVars } from "@sveltejs/kit/env";

const projectName = "{{project_name}}";

// Read when the app starts rather than baked in at build time, so the same
// build can run in more than one place. `public` is what lets the browser see
// a variable; anything without it is server-only.
//
// The name falls back to the project's own, so an unset variable still renders
// something true rather than an empty heading. The API base is deliberately
// empty when unset: a default would be a URL somebody ships to production
// without noticing, where an empty value is visible in the page.
export const variables = defineEnvVars({
  PUBLIC_APP_NAME: {
    public: true,
    schema: (value) => value ?? projectName,
  },
  PUBLIC_API_BASE: {
    public: true,
    schema: (value) => value ?? "",
  },
});
