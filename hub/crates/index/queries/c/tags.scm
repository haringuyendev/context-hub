(struct_specifier name: (type_identifier) @name body: (_)) @definition.struct
(enum_specifier name: (type_identifier) @name body: (_)) @definition.enum
(function_definition
  declarator: (function_declarator declarator: (identifier) @name)) @definition.function

(preproc_include path: [(system_lib_string) (string_literal)] @import)

(call_expression function: (identifier) @name) @reference.call
