"use client";

import Link from "next/link";
import { Boxes, Server, ShieldCheck } from "lucide-react";
import { useGuardrails } from "@/api/queries/guardrails";
import { useModels } from "@/api/queries/models";
import { useProviders } from "@/api/queries/providers";
import { NoAccess } from "@/components/no-access";
import { Card, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { useCan } from "@/lib/permissions";

export default function SettingsPage() {
  if (!useCan("settings:read")) return <NoAccess />;
  return <Settings />;
}

function Settings() {
  const providers = useProviders();
  const models = useModels();
  const guardrails = useGuardrails();

  const cards = [
    {
      href: "/providers",
      icon: Server,
      title: "Providers",
      description: "Upstream APIs requests are forwarded to, with encrypted keys.",
      count: providers.data?.length,
    },
    {
      href: "/models",
      icon: Boxes,
      title: "Models",
      description: "The catalog callers pick from, with fallbacks and prices.",
      count: models.data?.length,
    },
    {
      href: "/guardrails",
      icon: ShieldCheck,
      title: "Guardrails",
      description: "Checks that block or mask what callers send, chosen per request.",
      count: guardrails.data?.length,
    },
  ];

  return (
    <div className="space-y-6">
      <div>
        <h1 className="text-2xl font-semibold">Settings</h1>
        <p className="text-sm text-muted-foreground">Configure the gateway.</p>
      </div>
      <div className="grid gap-4 sm:grid-cols-2 lg:grid-cols-3">
        {cards.map((c) => (
          <Link key={c.href} href={c.href} className="rounded-xl outline-none focus-visible:ring-3 focus-visible:ring-ring/50">
            <Card className="h-full transition-colors hover:border-ring">
              <CardHeader>
                <c.icon className="size-5 text-muted-foreground" />
                <CardTitle>{c.title}</CardTitle>
                <CardDescription>{c.description}</CardDescription>
                {c.count != null && (
                  <p className="text-sm text-muted-foreground">
                    {c.count} configured
                  </p>
                )}
              </CardHeader>
            </Card>
          </Link>
        ))}
      </div>
    </div>
  );
}
