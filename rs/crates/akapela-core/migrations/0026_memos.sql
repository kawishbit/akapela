CREATE TABLE `memos` (
	`id` text PRIMARY KEY NOT NULL,
	`name` text NOT NULL,
	`note` text DEFAULT '' NOT NULL,
	`duration_ms` integer NOT NULL,
	`audio_path` text NOT NULL,
	`trim_start_ms` integer DEFAULT 0 NOT NULL,
	`trim_end_ms` integer,
	`sound` text NOT NULL,
	`export_format` text,
	`exported_at` integer,
	`created_at` integer NOT NULL,
	`updated_at` integer NOT NULL
);
--> statement-breakpoint
CREATE TABLE `memo_presets` (
	`id` text PRIMARY KEY NOT NULL,
	`name` text NOT NULL,
	`sound` text NOT NULL,
	`built_in` integer DEFAULT false NOT NULL,
	`created_at` integer NOT NULL,
	`updated_at` integer NOT NULL
);
--> statement-breakpoint
-- The four built-ins (#101). Static ids and timestamps, as the Track Presets'.
INSERT INTO `memo_presets` (`id`, `name`, `sound`, `built_in`, `created_at`, `updated_at`) VALUES
	('memo-preset-warm', 'Warm', '{"pitchOn":true,"pitchSemitones":0,"eqOn":true,"lowDb":3,"midDb":0,"highDb":-2,"filterOn":true,"highpassHz":60,"lowpassHz":14000,"reverbOn":true,"reverbAmount":20}', 1, 0, 0),
	('memo-preset-bright', 'Bright', '{"pitchOn":true,"pitchSemitones":0,"eqOn":true,"lowDb":-2,"midDb":1,"highDb":5,"filterOn":true,"highpassHz":100,"lowpassHz":20000,"reverbOn":true,"reverbAmount":10}', 1, 0, 1),
	('memo-preset-telephone', 'Telephone', '{"pitchOn":true,"pitchSemitones":0,"eqOn":true,"lowDb":-6,"midDb":6,"highDb":-6,"filterOn":true,"highpassHz":300,"lowpassHz":3400,"reverbOn":true,"reverbAmount":0}', 1, 0, 2),
	('memo-preset-hall', 'Hall', '{"pitchOn":true,"pitchSemitones":0,"eqOn":true,"lowDb":0,"midDb":0,"highDb":1,"filterOn":true,"highpassHz":60,"lowpassHz":20000,"reverbOn":true,"reverbAmount":55}', 1, 0, 3);
