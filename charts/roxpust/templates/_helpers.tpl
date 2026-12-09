{{/* Names and labels */}}
{{- define "roxpust.name" -}}
{{- .Chart.Name | trunc 63 | trimSuffix "-" -}}
{{- end -}}

{{- define "roxpust.fullname" -}}
{{- if contains .Chart.Name .Release.Name -}}
{{- .Release.Name | trunc 63 | trimSuffix "-" -}}
{{- else -}}
{{- printf "%s-%s" .Release.Name .Chart.Name | trunc 63 | trimSuffix "-" -}}
{{- end -}}
{{- end -}}

{{- define "roxpust.labels" -}}
helm.sh/chart: {{ printf "%s-%s" .Chart.Name .Chart.Version | replace "+" "_" | trunc 63 | trimSuffix "-" }}
app.kubernetes.io/name: {{ include "roxpust.name" . }}
app.kubernetes.io/instance: {{ .Release.Name }}
app.kubernetes.io/version: {{ .Chart.AppVersion | quote }}
app.kubernetes.io/managed-by: {{ .Release.Service }}
{{- end -}}

{{- define "roxpust.selectorLabels" -}}
app.kubernetes.io/name: {{ include "roxpust.name" . }}
app.kubernetes.io/instance: {{ .Release.Name }}
{{- end -}}

{{- define "roxpust.image" -}}
{{- printf "%s:%s" .Values.image.repository (.Values.image.tag | default .Chart.AppVersion) -}}
{{- end -}}

{{/* The Secret this chart makes for literal values; existingSecret values take precedence. */}}
{{- define "roxpust.secretName" -}}
{{- printf "%s-secrets" (include "roxpust.fullname" .) -}}
{{- end -}}

{{/* A secretKeyRef to a key, from an existing Secret when one is named, else from the chart's Secret. */}}
{{- define "roxpust.secretRef" -}}
{{- $existing := index . 0 -}}
{{- $key := index . 1 -}}
{{- $fallback := index . 2 -}}
valueFrom:
  secretKeyRef:
    name: {{ $existing | default (printf "%s-secrets" $fallback) }}
    key: {{ $key }}
{{- end -}}

{{/* The public origin users reach: set, or derived from the ingress host. */}}
{{- define "roxpust.publicOrigin" -}}
{{- if .Values.publicOrigin -}}
{{- .Values.publicOrigin | trimSuffix "/" -}}
{{- else if .Values.ingress.enabled -}}
{{- printf "%s://%s" (ternary "https" "http" .Values.ingress.tls) .Values.ingress.host -}}
{{- else -}}
{{- "http://localhost:8080" -}}
{{- end -}}
{{- end -}}

{{/* The ROX_* variables both Deployments share. */}}
{{- define "roxpust.env" -}}
- name: ROX_BASE_PATH
  value: {{ .Values.basePath | quote }}
- name: ROX_PUBLIC_ORIGIN
  value: {{ include "roxpust.publicOrigin" . | quote }}
- name: ROX_COOKIE_SECURE
  value: {{ hasPrefix "https://" (include "roxpust.publicOrigin" .) | ternary "true" "false" | quote }}
- name: ROX_TRUSTED_PROXIES
  value: {{ .Values.trustedProxies | quote }}
- name: ROX_LOG_FORMAT
  value: {{ .Values.logFormat | quote }}
- name: ROX_STATIC_DIR
  value: /app/static
- name: ROX_REQUIRE_BUILD_INFO
  value: "true"
- name: ROX_DB_URL
  value: {{ required "database.url is required" .Values.database.url | quote }}
- name: ROX_DB_USER
  value: {{ .Values.database.user | quote }}
- name: ROX_DB_POOL_SIZE
  value: {{ .Values.database.poolSize | quote }}
- name: ROX_DB_PASSWORD
  {{- include "roxpust.secretRef" (list .Values.database.existingSecret "password" (include "roxpust.fullname" .)) | nindent 2 }}
{{- if .Values.search.url }}
- name: ROX_SEARCH_URL
  value: {{ .Values.search.url | quote }}
- name: ROX_SEARCH_INDEX
  value: {{ .Values.search.index | quote }}
- name: ROX_SEARCH_INDEXER
  value: {{ .Values.search.indexer | quote }}
- name: ROX_SEARCH_KEY
  {{- include "roxpust.secretRef" (list .Values.search.existingSecret "masterKey" (include "roxpust.fullname" .)) | nindent 2 }}
{{- end }}
{{- if eq .Values.storage.provider "external" }}
- name: ROX_STORAGE_ENDPOINT
  value: {{ required "storage.endpoint is required with storage.provider external" .Values.storage.endpoint | quote }}
- name: ROX_STORAGE_PUBLIC
  value: {{ required "storage.publicEndpoint is required: browsers reach files through it" .Values.storage.publicEndpoint | quote }}
- name: ROX_STORAGE_BUCKET
  value: {{ .Values.storage.bucket | quote }}
- name: ROX_STORAGE_REGION
  value: {{ .Values.storage.region | quote }}
- name: ROX_STORAGE_KEY
  {{- include "roxpust.secretRef" (list .Values.storage.existingSecret "accessKey" (include "roxpust.fullname" .)) | nindent 2 }}
- name: ROX_STORAGE_SECRET
  {{- include "roxpust.secretRef" (list .Values.storage.existingSecret "secretKey" (include "roxpust.fullname" .)) | nindent 2 }}
{{- end }}
- name: ROX_AUTH_LOCAL
  value: {{ .Values.auth.local.enabled | quote }}
- name: ROX_AUTH_SIGNUP
  value: {{ .Values.auth.local.signup | quote }}
{{- if .Values.auth.oidc.issuer }}
- name: ROX_OIDC_ISSUER
  value: {{ .Values.auth.oidc.issuer | quote }}
- name: ROX_OIDC_CLIENT_ID
  value: {{ required "auth.oidc.clientId is required with an issuer" .Values.auth.oidc.clientId | quote }}
- name: ROX_OIDC_CLIENT_SECRET
  {{- include "roxpust.secretRef" (list .Values.auth.oidc.clientSecretExistingSecret "clientSecret" (include "roxpust.fullname" .)) | nindent 2 }}
- name: ROX_OIDC_ALLOWED_DOMAINS
  value: {{ .Values.auth.oidc.allowedDomains | quote }}
{{- end }}
{{- if .Values.auth.bootstrapAdmin.user }}
- name: ROX_BOOTSTRAP_ADMIN_USER
  value: {{ .Values.auth.bootstrapAdmin.user | quote }}
- name: ROX_BOOTSTRAP_ADMIN_PASSWORD_HASH
  {{- include "roxpust.secretRef" (list "" "bootstrapPasswordHash" (include "roxpust.fullname" .)) | nindent 2 }}
{{- end }}
{{- with .Values.extraEnv }}
{{- toYaml . | nindent 0 }}
{{- end }}
{{- end -}}
