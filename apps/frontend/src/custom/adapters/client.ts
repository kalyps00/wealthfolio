import { profileFetch } from "@/features/profiles/session";

const CUSTOM_API_PREFIX = "/api/v1/custom";

export interface CustomHealthStatus {
  status: string;
  schemaVersion: number;
  tables: string[];
}

export class CustomApiError extends Error {
  readonly status: number;

  constructor(status: number, message: string) {
    super(message);
    this.name = "CustomApiError";
    this.status = status;
  }
}

export async function customRequest<T>(path: string, init?: RequestInit): Promise<T> {
  const normalizedPath = path.startsWith("/") ? path : `/${path}`;
  const response = await profileFetch(`${CUSTOM_API_PREFIX}${normalizedPath}`, {
    ...init,
    headers: {
      "Content-Type": "application/json",
      ...init?.headers,
    },
  });

  if (!response.ok) {
    const message = await response.text().catch(() => response.statusText);
    throw new CustomApiError(response.status, message || `HTTP ${response.status}`);
  }

  if (response.status === 204) {
    return undefined as T;
  }

  return (await response.json()) as T;
}

export function getCustomHealth(): Promise<CustomHealthStatus> {
  return customRequest<CustomHealthStatus>("/health");
}
