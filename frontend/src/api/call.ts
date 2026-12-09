import type { components } from './generated/schema';

export type Schemas = components['schemas'];

/** An API error with its stable code (TD-3): switch on code, show detail. */
export class ApiError extends Error {
  constructor(readonly status: number, readonly code: string, detail: string | undefined) {
    super(detail || code);
  }
}

type Result<T> = { data?: T; error?: unknown; response: Response };

/** Unwraps an openapi-fetch call: the data, or an ApiError carrying the problem's code and detail. */
export async function call<T>(p: Promise<Result<T>>): Promise<T> {
  const { data, error, response } = await p;
  if (!response.ok) {
    const e = (error ?? {}) as { code?: string; detail?: string };
    throw new ApiError(response.status, e.code ?? 'server.error', e.detail);
  }
  return data as T;
}

/** The message to show for a failed call. */
export function message(e: unknown): string {
  if (e instanceof ApiError) return e.message;
  return 'Something went wrong; try again';
}
