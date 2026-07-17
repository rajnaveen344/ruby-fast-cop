# frozen_string_literal: true

# Regenerates src/correction_metadata.rs from the active RuboCop bundle.
#
# Usage:
#   BUNDLE_GEMFILE=scripts/parity_bundles/sidekiq.gemfile \
#     bundle exec ruby scripts/regenerate_correction_metadata.rb

require "rubocop"

output = File.expand_path("../src/correction_metadata.rs", __dir__)
registry = RuboCop::Cop::Registry.all

File.open(output, "w") do |file|
  file.puts "//! Auto-generated correction ordering metadata."
  file.puts "//!"
  file.puts "//! Source: RuboCop #{RuboCop::Version::STRING} runtime registry."
  file.puts "//!"
  file.puts "//! Regenerate with `scripts/regenerate_correction_metadata.rb`."
  file.puts
  file.puts "/// Return one cop's position in the RuboCop runtime registry."
  file.puts "pub fn cop_order(cop_name: &str) -> usize {"
  file.puts "    match cop_name {"
  registry.each_with_index { |cop, index| file.puts "        #{cop.cop_name.inspect} => #{index}," }
  file.puts "        _ => usize::MAX,"
  file.puts "    }"
  file.puts "}"
  file.puts
  file.puts "/// Return cops suppressed after this cop's corrector is accepted."
  file.puts "pub fn autocorrect_incompatible_with(cop_name: &str) -> &'static [&'static str] {"
  file.puts "    match cop_name {"
  registry.each do |cop|
    incompatible = cop.autocorrect_incompatible_with
    next if incompatible.empty?

    names = incompatible.map { |other| other.cop_name.inspect }.join(", ")
    file.puts "        #{cop.cop_name.inspect} => &[#{names}],"
  end
  file.puts "        _ => &[],"
  file.puts "    }"
  file.puts "}"
end

abort "rustfmt failed for #{output}" unless system("rustfmt", output)

warn "Wrote #{output}"
