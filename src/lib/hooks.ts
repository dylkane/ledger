import { useMutation, useQuery, useQueryClient, type UseQueryOptions } from "@tanstack/react-query";
import { api } from "./api";
import { toast } from "../components/Toast";
import type { Bootstrap, Entity, LedgerAccount } from "./types";

export function useApi<T = any>(cmd: string, args: Record<string, unknown> = {}, opts: Partial<UseQueryOptions<T>> = {}) {
  return useQuery<T>({ queryKey: [cmd, args], queryFn: () => api<T>(cmd, args), ...opts });
}

/** Runs a command, refreshes every query (all data is local and cheap), and toasts errors. */
export function useAction<A extends Record<string, unknown> = Record<string, unknown>, R = any>(
  cmd: string,
  opts: { success?: string | ((r: R) => string); silent?: boolean } = {},
) {
  const qc = useQueryClient();
  return useMutation<R, Error, A>({
    mutationFn: (args: A) => api<R>(cmd, args),
    onSuccess: (r) => {
      qc.invalidateQueries();
      if (opts.success) toast(typeof opts.success === "function" ? opts.success(r) : opts.success, "success");
    },
    onError: (e) => {
      if (!opts.silent) toast(e.message, "error");
    },
  });
}

export function useBootstrap() {
  return useApi<Bootstrap>("bootstrap", {}, { staleTime: 30_000 });
}

export function useEntities(): Entity[] {
  return useBootstrap().data?.entities ?? [];
}

export function useEntityMap(): Record<number, Entity> {
  const list = useEntities();
  return Object.fromEntries(list.map((e) => [e.id, e]));
}

export function useAccounts(entityId?: number | null): LedgerAccount[] {
  const all = useBootstrap().data?.accounts ?? [];
  return entityId == null ? all : all.filter((a) => a.entity_id === entityId);
}

export function useToday(): string {
  return useBootstrap().data?.today ?? new Date().toISOString().slice(0, 10);
}
