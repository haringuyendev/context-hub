(function_definition name: (word) @name) @definition.function

(command
  name: (command_name (word) @_c)
  argument: (word) @import
  (#any-of? @_c "source" "."))

(command name: (command_name (word) @name)) @reference.call
