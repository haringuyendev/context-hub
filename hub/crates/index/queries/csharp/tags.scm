(class_declaration name: (identifier) @name) @definition.class
(struct_declaration name: (identifier) @name) @definition.struct
(record_declaration name: (identifier) @name) @definition.class
(interface_declaration name: (identifier) @name) @definition.interface
(enum_declaration name: (identifier) @name) @definition.enum
(method_declaration name: (identifier) @name) @definition.method

(using_directive [(identifier) (qualified_name)] @import)

(invocation_expression function: (identifier) @name) @reference.call
(invocation_expression
  function: (member_access_expression expression: (_) @receiver name: (identifier) @name)) @reference.call
(object_creation_expression type: (identifier) @name) @reference.class
