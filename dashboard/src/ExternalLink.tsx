import type { ReactNode } from "react";

/**
 * A link to another site, opened without handing it this page. Where there is no address to go to,
 * what the link said is still shown, as plain text, so a fact such as a pull request's number is
 * not lost with the link.
 */
export function ExternalLink({ href, className, children }: { readonly href: string | null; readonly className?: string; readonly children: ReactNode }) {
  if (href === null) return <span className={className}>{children}</span>;
  return (
    <a className={className} href={href} rel="noreferrer noopener">
      {children}
    </a>
  );
}
