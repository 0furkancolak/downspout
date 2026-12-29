export interface Progress {
  /** Bytes that are here, with those of an earlier try. */
  received: number
  /** Missing when the server does not say it. */
  size?: number
  /** Bytes in a second, over the last three. */
  speed: number
  connections: number
}

export interface Options {
  /** From 1 to 32. Without it, as many as make it faster. */
  connections?: number
  /** More lines for the server, such as Authorization. */
  headers?: Record<string, string> | Iterable<[string, string]>
  /** The file has to have it, or there is an error and no file. */
  sha256?: string
  /** The most bytes in a second. 0 is no limit. */
  limit?: number
  /** Is called about ten times a second, and once at the end. */
  onProgress?: (progress: Progress) => void
  /** Stops the download. What is here already stays, so that the same download can go on later. */
  signal?: AbortSignal
}

export type ErrorCode =
  | 'ERR_DOWNLOAD_INVALID'
  | 'ERR_DOWNLOAD_STOPPED'
  | 'ERR_DOWNLOAD_CHECKSUM'
  | 'ERR_DOWNLOAD_FAILED'

export class DownloadError extends Error {
  code: ErrorCode
}

/** Exactly this file. One that is there already is replaced once the new one is whole. Gives back where it is. */
export function download(url: string | URL, file: string, options?: Options): Promise<string>
/**
 * With the name that the server gives, into the folder or else the current one. A name that is taken gets a number.
 * Gives back where the file is.
 */
export function download(url: string | URL, options?: Options & { folder?: string }): Promise<string>
