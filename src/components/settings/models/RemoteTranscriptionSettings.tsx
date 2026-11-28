import React, { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, type RemoteProviderInput } from "@/bindings";
import { useSettingsStore } from "@/stores/settingsStore";
import { SettingContainer, SettingsGroup, ToggleSwitch } from "@/components/ui";
import { Input } from "@/components/ui/Input";

const emptyProvider: RemoteProviderInput = {
  enabled: false,
  url: "",
  api_key: "",
  model: "",
  language: "",
  format: "open_ai",
};

type ProviderFields = {
  provider: RemoteProviderInput;
  fallback?: boolean;
  saving: boolean;
  update: (patch: Partial<RemoteProviderInput>) => void;
};

const RemoteProviderFields: React.FC<ProviderFields> = ({
  provider,
  fallback,
  saving,
  update,
}) => {
  const { t } = useTranslation("remoteTranscription");
  const raw = provider.format === "raw_wav";
  const field = (
    key: "url" | "api_key" | "model" | "language",
    label: string,
    description: string,
    placeholder?: string,
  ) => (
    <SettingContainer title={label} description={description} grouped>
      <Input
        aria-label={label}
        value={provider[key]}
        onChange={(event) => update({ [key]: event.target.value })}
        type={key === "api_key" ? "password" : "text"}
        disabled={saving}
        placeholder={placeholder}
        autoComplete="off"
        autoCapitalize="none"
        spellCheck={false}
        className="w-80 max-w-full"
      />
    </SettingContainer>
  );
  return (
    <SettingsGroup title={t(fallback ? "fallbackTitle" : "primaryTitle")}>
      <ToggleSwitch
        checked={provider.enabled}
        onChange={(enabled) => update({ enabled })}
        disabled={saving}
        label={t(fallback ? "fallbackEnabled" : "enabled")}
        description={t(fallback ? "fallbackDescription" : "enabledDescription")}
        descriptionMode="inline"
        grouped
      />
      <SettingContainer
        title={t("format")}
        description={t("formatDescription")}
        grouped
      >
        <select
          aria-label={t("format")}
          value={provider.format}
          disabled={saving}
          onChange={(event) =>
            update({
              format: event.target.value === "raw_wav" ? "raw_wav" : "open_ai",
            })
          }
          className="w-80 max-w-full rounded-md border border-line-strong bg-wash px-3 py-2 text-sm"
        >
          <option value="open_ai">{t("formatOpenAi")}</option>
          <option value="raw_wav">{t("formatRawWav")}</option>
        </select>
      </SettingContainer>
      {field(
        "url",
        t("url"),
        t(raw ? "urlRawDescription" : "urlDescription"),
        raw
          ? "https://api.smallest.ai/waves/v1/stt/"
          : fallback
            ? "https://…"
            : "http://localhost:8000/api/v1",
      )}
      {field(
        "api_key",
        t("apiKey"),
        t(fallback ? "fallbackKeyDescription" : "apiKeyDescription"),
      )}
      {field(
        "model",
        t("model"),
        t(fallback ? "fallbackModelDescription" : "modelDescription"),
        raw ? "pulse" : "whisper-1",
      )}
      {field(
        "language",
        t("language"),
        t("languageDescription"),
        raw ? "hi" : "en",
      )}
    </SettingsGroup>
  );
};

export const RemoteTranscriptionSettings: React.FC = () => {
  const { t } = useTranslation("remoteTranscription");
  const settings = useSettingsStore((state) => state.settings);
  const refreshSettings = useSettingsStore((state) => state.refreshSettings);
  const [primary, setPrimary] = useState(emptyProvider);
  const [fallback, setFallback] = useState(emptyProvider);
  const [saving, setSaving] = useState(false);
  const [status, setStatus] = useState<{ ok: boolean; message: string } | null>(
    null,
  );

  useEffect(() => {
    if (!settings) return;
    setPrimary({
      enabled: settings.remote_transcription_enabled ?? false,
      url: settings.remote_transcription_url ?? "",
      api_key: settings.remote_transcription_api_keys?.remote ?? "",
      model: settings.remote_transcription_model ?? "",
      format: settings.remote_transcription_format ?? "open_ai",
      language: settings.remote_transcription_language ?? "",
    });
    setFallback({
      enabled: settings.remote_transcription_fallback_enabled ?? false,
      url: settings.remote_transcription_fallback_url ?? "",
      api_key: settings.remote_transcription_api_keys?.fallback ?? "",
      model: settings.remote_transcription_fallback_model ?? "",
      format: settings.remote_transcription_fallback_format ?? "open_ai",
      language: settings.remote_transcription_fallback_language ?? "",
    });
  }, [settings]);

  const save = async () => {
    setSaving(true);
    setStatus(null);
    try {
      const result = await commands.changeRemoteTranscriptionProviders(
        primary,
        fallback,
      );
      if (result.status === "ok") {
        await refreshSettings();
        setStatus({ ok: true, message: t("saved") });
      } else {
        setStatus({ ok: false, message: result.error });
      }
    } catch {
      setStatus({ ok: false, message: t("saveError") });
    } finally {
      setSaving(false);
    }
  };

  return (
    <>
      <RemoteProviderFields
        provider={primary}
        saving={saving}
        update={(patch) => {
          setPrimary((value) => ({ ...value, ...patch }));
          setStatus(null);
        }}
      />
      <RemoteProviderFields
        provider={fallback}
        fallback
        saving={saving}
        update={(patch) => {
          setFallback((value) => ({ ...value, ...patch }));
          setStatus(null);
        }}
      />
      <div className="flex items-center justify-end gap-3 p-3">
        <span
          role="status"
          className={status?.ok === false ? "text-sm text-red-500" : "text-sm"}
        >
          {status?.message}
        </span>
        <button
          type="button"
          disabled={saving || !settings}
          onClick={() => void save()}
          className="cursor-pointer rounded-md border border-line-strong bg-wash px-3 py-2 text-sm font-semibold hover:bg-logo-primary/10 disabled:cursor-default disabled:opacity-50"
        >
          {t("save")}
        </button>
      </div>
    </>
  );
};
