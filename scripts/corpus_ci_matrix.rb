#!/usr/bin/env ruby
# frozen_string_literal: true

require "json"

manifest = ARGV.fetch(0)
include_heavy = ARGV.include?("--include-heavy")
repo_root = File.expand_path("..", File.dirname(manifest))
targets = []
names = {}

File.foreach(manifest, chomp: true).with_index(1) do |line, line_number|
  next if line.empty? || line.start_with?("#")

  fields = line.split("\t", -1)
  abort "error: malformed target row #{line_number}: expected 10 columns" unless fields.length == 10

  name, url, _fetch_ref, checkout_ref, _ruby, paths, tier, _notes, bundle, extra_args = fields
  abort "error: duplicate corpus target: #{name}" if names[name]
  abort "error: invalid corpus target name: #{name.inspect}" unless /\A[a-z][a-z0-9_-]*\z/.match?(name)
  abort "error: invalid corpus URL for #{name}" unless %r{\Ahttps://}.match?(url)
  abort "error: invalid checkout SHA for #{name}" unless /\A[0-9a-f]{40}\z/.match?(checkout_ref)
  abort "error: empty paths for #{name}" if paths.empty?
  abort "error: invalid tier for #{name}: #{tier}" unless %w[exact crash heavy].include?(tier)
  abort "error: missing bundle for #{name}" if bundle.empty?
  bundle_path = File.expand_path(bundle, repo_root)
  abort "error: bundle file not found for #{name}: #{bundle}" unless File.file?(bundle_path)
  abort "error: bundle lock not found for #{name}: #{bundle}.lock" unless File.file?("#{bundle_path}.lock")
  abort "error: empty extra-args marker for #{name}" if extra_args.empty?

  names[name] = true
  next if tier == "heavy" && !include_heavy
  next unless tier == "exact" || tier == "heavy"

  targets << name
end

abort "error: corpus CI matrix is empty" if targets.empty?
puts JSON.generate(target: targets)
