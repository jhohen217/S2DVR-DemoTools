export function requireEnv(name: string): string {
	const value = Bun.env[name]?.trim();
	if (!value) throw new Error(`Missing required environment variable ${name} (set it in .env)`);
	return value;
}
