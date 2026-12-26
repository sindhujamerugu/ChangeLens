import { clsx, type ClassValue } from "clsx";
import { twMerge } from "tailwind-merge";
import type { SymbolIdDto } from "@/types/api";

export function cn(...inputs: ClassValue[]): string {
  return twMerge(clsx(inputs));
}

/**
 * Build a collision-free identity key from all SymbolIdDto fields.
 * Never use `display` alone as a graph node ID or map key.
 */
export function getSymbolIdentityKey(sym: SymbolIdDto): string {
  return JSON.stringify([
    sym.crate_root_file,
    sym.crate_confidence,
    sym.file,
    sym.mod_path,
    sym.impl_context,
    sym.fn_name,
    sym.fn_def_index,
  ]);
}
