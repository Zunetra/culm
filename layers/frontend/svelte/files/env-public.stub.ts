/* Stands in for SvelteKit's $app/env/public module under vitest. The bare
 * svelte plugin the component tests run under never creates that module the
 * way SvelteKit's own plugin would. These are the values env.ts gives when
 * nothing is configured. */
export const PUBLIC_APP_NAME = "{{project_name}}";
export const PUBLIC_API_BASE = "";
