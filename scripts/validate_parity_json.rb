#!/usr/bin/env ruby
# frozen_string_literal: true

require "json"

SEVERITY_CODES = {
  "info" => "I",
  "convention" => "C",
  "refactor" => "R",
  "warning" => "W",
  "error" => "E",
  "fatal" => "F"
}.freeze
COP_NAME = /\A[A-Z][A-Za-z]+\/[A-Z][A-Za-z0-9]+\z/

def fail_validation(message)
  warn "error: invalid parity JSON: #{message}"
  exit 2
end

def require_type(value, type, path)
  fail_validation("#{path} must be #{type}") unless value.is_a?(type)
  value
end

def require_integer(value, path, minimum: 0)
  fail_validation("#{path} must be an integer >= #{minimum}") unless value.is_a?(Integer) && value >= minimum
  value
end

input, emacs_output = ARGV
fail_validation("usage: #{$PROGRAM_NAME} INPUT_JSON OUTPUT_EMACS") unless input && emacs_output && ARGV.length == 2

begin
  document = JSON.parse(File.binread(input))
rescue JSON::ParserError => e
  fail_validation("#{input}: #{e.message}")
rescue SystemCallError => e
  fail_validation(e.message)
end

require_type(document, Hash, "document")
files = require_type(document["files"], Array, "files")
summary = require_type(document["summary"], Hash, "summary")
target_count = require_integer(summary["target_file_count"], "summary.target_file_count", minimum: 1)
inspected_count = require_integer(summary["inspected_file_count"], "summary.inspected_file_count", minimum: 1)
offense_count = require_integer(summary["offense_count"], "summary.offense_count")

fail_validation("summary.inspected_file_count exceeds target_file_count") if inspected_count > target_count
fail_validation("files length #{files.length} != inspected_file_count #{inspected_count}") unless files.length == inspected_count

records = []
actual_offense_count = 0
files.each_with_index do |file, file_index|
  file_path = "files[#{file_index}]"
  require_type(file, Hash, file_path)
  path = require_type(file["path"], String, "#{file_path}.path")
  fail_validation("#{file_path}.path must not be empty") if path.empty?
  offenses = require_type(file["offenses"], Array, "#{file_path}.offenses")

  offenses.each_with_index do |offense, offense_index|
    offense_path = "#{file_path}.offenses[#{offense_index}]"
    require_type(offense, Hash, offense_path)
    severity = require_type(offense["severity"], String, "#{offense_path}.severity")
    severity_code = SEVERITY_CODES[severity]
    fail_validation("#{offense_path}.severity is unknown: #{severity.inspect}") unless severity_code
    message = require_type(offense["message"], String, "#{offense_path}.message")
    cop_name = require_type(offense["cop_name"], String, "#{offense_path}.cop_name")
    fail_validation("#{offense_path}.cop_name is malformed: #{cop_name.inspect}") unless COP_NAME.match?(cop_name)
    correctable = offense["correctable"]
    fail_validation("#{offense_path}.correctable must be boolean") unless correctable == true || correctable == false

    location = require_type(offense["location"], Hash, "#{offense_path}.location")
    line = require_integer(location["line"], "#{offense_path}.location.line", minimum: 1)
    column = require_integer(location["column"], "#{offense_path}.location.column", minimum: 1)
    require_integer(location["length"], "#{offense_path}.location.length")

    clean_message = message.gsub(/\r\n?|\n/, "\\n")
    correction = correctable ? "[Correctable] " : ""
    records << "#{path}:#{line}:#{column}: #{severity_code}: #{correction}#{cop_name}: #{clean_message}"
    actual_offense_count += 1
  end
end

if actual_offense_count != offense_count
  fail_validation("summary.offense_count #{offense_count} != offense records #{actual_offense_count}")
end

begin
  File.binwrite(emacs_output, records.join("\n") + (records.empty? ? "" : "\n"))
rescue SystemCallError => e
  fail_validation(e.message)
end
