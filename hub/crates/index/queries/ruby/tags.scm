(class name: (constant) @name) @definition.class
(module name: (constant) @name) @definition.module
(method name: (identifier) @name) @definition.function
(singleton_method name: (identifier) @name) @definition.function

(call
  !receiver
  method: (identifier) @_m
  arguments: (argument_list (string (string_content) @import))
  (#any-of? @_m "require" "require_relative" "load"))

(call !receiver method: (identifier) @name) @reference.call
(call receiver: (_) @receiver method: (identifier) @name) @reference.call
