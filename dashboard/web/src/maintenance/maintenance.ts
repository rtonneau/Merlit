// The Maintenance view's pure parts: the four commands and what to say about them, when to ask
// first, when to poll, and the rows of the check's result. The server side is
// `GET /api/maintenance` and `POST /api/maintenance/{command}` (dashboard/src/maintenance.rs).

import type { CheckError, CommandResult, CommandStatus, MaintenanceState } from '../generated/api.js';

export const COMMANDS = ['check', 'rebuild', 'vectors', 'templates'] as const;
export type CommandName = (typeof COMMANDS)[number];

/** How often the state is read again while a command runs. */
export const POLL_MS = 1500;

export interface CommandInfo {
  title: string;
  /** What the command does. */
  what: string;
  /** The question asked before it starts; null when it starts at once. */
  ask: string | null;
}

export const INFO: Record<CommandName, CommandInfo> = {
  check: { title: 'Check', what: 'Checks the base: every card, record and generated file, and lists the errors and warnings it finds (merlit check).', ask: null },
  rebuild: { title: 'Rebuild', what: 'Builds INDEX.md, library.bib, records.sql and records.sqlite again from the cards (merlit build).', ask: null },
  vectors: {
    title: 'Vectors',
    what: 'Updates the Vector cache that the Semantic view searches (merlit embed).',
    ask: 'Update the Vector cache? It may take several minutes (about 10 for a first build), and the embedding model may be downloaded first.',
  },
  templates: {
    title: 'Templates',
    what: 'Rewrites the template files of the Data root: AGENTS.md, CLAUDE.md, the tasks, issues and synthesis READMEs and the skills (merlit data update).',
    ask: 'Update the template files? Any edit you made to these files in the Data root is overwritten.',
  },
};

/** The command that runs, or null. */
export function running(s: MaintenanceState | null): CommandName | null {
  return s ? (COMMANDS.find((c) => s[c].state === 'running') ?? null) : null;
}

export const startUrl = (c: CommandName): string => `/api/maintenance/${c}`;

/** The line under a command: where it is, and when and how it last ended. */
export function statusLine(st: CommandStatus): string {
  switch (st.state) {
    case 'idle':
      return 'Not run since the server started.';
    case 'running':
      return `Running${st.progress ? `: ${st.progress}` : '...'}`;
    case 'done':
      return `Done${st.ended ? ` at ${st.ended.replace('T', ' ')}` : ''}.`;
    case 'failed':
      return `Failed${st.ended ? ` at ${st.ended.replace('T', ' ')}` : ''}: ${st.error ?? 'no reason given'}`;
  }
}

/** A one-line summary of a result. */
export function summary(r: CommandResult): string {
  switch (r.kind) {
    case 'check':
      return `${String(r.papers)} paper(s): ${String(r.errors.length)} error(s), ${String(r.warnings.length)} warning(s).`;
    case 'rebuild': {
      const bad = r.files.filter((f) => f.error).length;
      return `${String(r.files.length - bad)} of ${String(r.files.length)} file(s) built.`;
    }
    case 'vectors':
      return `${String(r.embedded)} of ${String(r.total)} text(s) embedded.`;
    case 'templates':
      return r.lines.length ? `${String(r.lines.length)} file(s) written.` : 'No template file changed.';
  }
}

/** The errors of a check by paper: a paper's errors together, the errors of no paper last. */
export function groupErrors(errors: CheckError[]): { paper: string | null; errors: CheckError[] }[] {
  const groups = new Map<string | null, CheckError[]>();
  for (const e of errors) groups.set(e.paper, [...(groups.get(e.paper) ?? []), e]);
  const papers = [...groups.keys()].filter((p): p is string => p !== null);
  const rows = papers.map((paper) => ({ paper, errors: groups.get(paper) ?? [] }));
  const other = groups.get(null);
  return other ? [...rows, { paper: null, errors: other }] : rows;
}
