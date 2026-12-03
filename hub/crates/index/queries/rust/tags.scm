(struct_item name: (type_identifier) @name) @definition.struct
(enum_item name: (type_identifier) @name) @definition.enum
(trait_item name: (type_identifier) @name) @definition.interface
; an impl block is not a symbol: it names the type its methods belong to (tags.rs keeps it as a container only)
(impl_item type: (type_identifier) @name) @definition.impl
(impl_item type: (generic_type type: (type_identifier) @name)) @definition.impl
(function_item name: (identifier) @name) @definition.function

(use_declaration argument: (_) @import)

(call_expression function: (identifier) @name) @reference.call
(call_expression function: (scoped_identifier path: (_) @path name: (identifier) @name)) @reference.call
(call_expression
  function: (field_expression value: (_) @receiver field: (field_identifier) @name)) @reference.call