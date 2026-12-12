import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import './index.css';
import { PostHogProvider } from '@posthog/react';
import posthog from 'posthog-js';

import App from '@/src/App.tsx';

const apiKey = import.meta.env.VITE_POSTHOG_KEY;
const apiHost = import.meta.env.VITE_POSTHOG_HOST;

if (apiKey && apiHost) {
	posthog.init(apiKey, {
		api_host: apiHost,
		defaults: '2026-08-30',
		capture_exceptions: {
			capture_unhandled_errors: true,
			capture_unhandled_rejections: true,
			capture_console_errors: false,
		},
		autocapture: false,
		capture_pageleave: true,
		capture_pageview: true,
		disable_session_recording: true,
		logs: {
			serviceName: 'cs2-demo-upgrade-web',
			environment: import.meta.env.MODE,
		},
	});
} else if (import.meta.env.DEV) {
	if (!apiKey) {
		console.error(
			'VITE_POSTHOG_KEY variable required by PostHog is missing or un-configured, this causes events to be silently missed. This error stops appearing once VITE_POSTHOG_KEY is configured',
		);
	}
	if (!apiHost) {
		console.error(
			'VITE_POSTHOG_HOST variable required by PostHog is missing or un-configured, this causes events to be silently missed. This error stops appearing once VITE_POSTHOG_HOST is configured',
		);
	}
}

createRoot(document.getElementById('root')!).render(
	<StrictMode>
		<PostHogProvider client={posthog}>
			<App />
		</PostHogProvider>
	</StrictMode>,
);
