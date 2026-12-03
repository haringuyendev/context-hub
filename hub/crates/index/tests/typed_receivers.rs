//! A call through a field, parameter or local whose type is in the repo goes to that type's method, in every
//! language. Each repo has two slices whose stores both have `save` and `find`, so no unique-name guess can link them.
use ctxhub_core::format::GEdge;
use ctxhub_index::lang;
use ctxhub_index::resolve::{resolve, ParsedFiles};
use ctxhub_index::tags;
use ctxhub_index::typescript::parse_ts;

fn edges_of(sources: &[(&str, &str)]) -> Vec<GEdge> {
    let mut files = ParsedFiles::default();
    for (path, text) in sources {
        if path.ends_with(".ts") {
            files.ts.push(parse_ts(path, text));
        } else {
            let spec = lang::for_path(path).unwrap();
            files.generic.push((
                path.to_string(),
                tags::extract(spec, path, text.as_bytes()).unwrap(),
            ));
        }
    }
    resolve(&files).0
}

/// Every call edge from `from_file` into another file goes to `to_file`, and at least one goes there by the receiver's type.
fn assert_typed(sources: &[(&str, &str)], from_file: &str, to_file: &str) {
    let edges = edges_of(sources);
    let out: Vec<&GEdge> = edges
        .iter()
        .filter(|e| {
            e.src.starts_with(&format!("{from_file}#"))
                && !e.dst.starts_with(&format!("{from_file}#"))
        })
        .collect();
    assert!(!out.is_empty(), "{from_file}: no edge out\n{edges:#?}");
    for e in &out {
        assert!(
            e.dst.starts_with(&format!("{to_file}#")),
            "{from_file}: {e:?}"
        );
    }
    assert!(
        out.iter().any(|e| e.reason == "receiver-type"),
        "{from_file}: {out:#?}"
    );
}

/// Both slices: `orders` calls only its own store, `billing` only its own.
fn assert_slices(sources: &[(&str, &str)]) {
    let svc = |slice: &str| {
        sources
            .iter()
            .find(|(p, _)| p.contains(slice) && p.contains("ervice"))
            .unwrap()
            .0
    };
    let store = |slice: &str| {
        sources
            .iter()
            .find(|(p, _)| p.contains(slice) && p.contains("tore"))
            .unwrap()
            .0
    };
    for slice in ["orders", "billing"] {
        assert_typed(sources, svc(slice), store(slice));
    }
}

#[test]
fn java_fields_parameters_and_locals() {
    assert_slices(&[
        (
            "src/orders/OrderService.java",
            "class OrderService { private OrderStore store;\n void put(int id) { store.save(id); this.store.find(id); }\n void again(OrderStore s) { s.save(1); var t = new OrderStore(); t.find(2); } }",
        ),
        ("src/orders/OrderStore.java", "class OrderStore { void save(int id) {} void find(int id) {} }"),
        (
            "src/billing/BillService.java",
            "class BillService { private final BillStore store;\n BillService(BillStore store) { this.store = store; }\n void put(int id) { store.save(id); store.find(id); } }",
        ),
        ("src/billing/BillStore.java", "class BillStore { void save(int id) {} void find(int id) {} }"),
    ]);
}

#[test]
fn go_struct_fields_declared_in_another_file() {
    assert_slices(&[
        (
            "orders/service.go",
            "package orders\nfunc (s *OrderService) Put(id int) { s.store.Save(id); s.store.Find(id) }\nfunc Again(st *OrderStore) { st.Save(1); x := &OrderStore{}; x.Find(2); y := NewOrderStore(); y.Save(3) }",
        ),
        ("orders/types.go", "package orders\ntype OrderService struct { store *OrderStore }"),
        (
            "orders/store.go",
            "package orders\ntype OrderStore struct {}\nfunc NewOrderStore() *OrderStore { return &OrderStore{} }\nfunc (o *OrderStore) Save(id int) {}\nfunc (o *OrderStore) Find(id int) {}",
        ),
        (
            "billing/service.go",
            "package billing\ntype BillService struct { store *BillStore }\nfunc (s *BillService) Put(id int) { s.store.Save(id); s.store.Find(id) }",
        ),
        (
            "billing/store.go",
            "package billing\ntype BillStore struct {}\nfunc (b *BillStore) Save(id int) {}\nfunc (b *BillStore) Find(id int) {}",
        ),
    ]);
}

#[test]
fn kotlin_constructor_properties_and_inferred_values() {
    assert_slices(&[
        (
            "src/orders/OrderService.kt",
            "class OrderService(private val store: OrderStore) {\n fun put(id: Int) { store.save(id); this.store.find(id) }\n fun again() { val t = OrderStore(); t.save(1) } }",
        ),
        ("src/orders/OrderStore.kt", "class OrderStore { fun save(id: Int) {} \n fun find(id: Int) {} }"),
        (
            "src/billing/BillService.kt",
            "class BillService { private val store = BillStore()\n fun put(id: Int) { store.save(id); store.find(id) } }",
        ),
        ("src/billing/BillStore.kt", "class BillStore { fun save(id: Int) {} \n fun find(id: Int) {} }"),
    ]);
}

#[test]
fn rust_typed_fields_and_parameters() {
    assert_slices(&[
        (
            "src/orders/service.rs",
            "pub struct OrderService { store: OrderStore }\nimpl OrderService { pub fn put(&self, id: u32) { self.store.save(id); self.store.find(id); }\n pub fn again(&self, s: &OrderStore) { s.save(1); let t = OrderStore::new(); t.find(2); } }",
        ),
        (
            "src/orders/store.rs",
            "pub struct OrderStore;\nimpl OrderStore { pub fn new() -> Self { OrderStore } pub fn save(&self, id: u32) {} pub fn find(&self, id: u32) {} }",
        ),
        (
            "src/billing/service.rs",
            "pub struct BillService { store: BillStore }\nimpl BillService { pub fn put(&self, id: u32) { self.store.save(id); self.store.find(id); } }",
        ),
        (
            "src/billing/store.rs",
            "pub struct BillStore;\nimpl BillStore { pub fn save(&self, id: u32) {} pub fn find(&self, id: u32) {} }",
        ),
    ]);
}

#[test]
fn php_typed_properties_and_promoted_constructors() {
    assert_slices(&[
        (
            "src/orders/OrderService.php",
            "<?php class OrderService { private OrderStore $store;\n function put($id) { $this->store->save($id); $this->store->find($id); } }",
        ),
        ("src/orders/OrderStore.php", "<?php class OrderStore { function save($id) {} function find($id) {} }"),
        (
            "src/billing/BillService.php",
            "<?php class BillService { function __construct(private BillStore $store) {}\n function put($id) { $this->store->save($id); $s = new BillStore(); $s->find($id); } }",
        ),
        ("src/billing/BillStore.php", "<?php class BillStore { function save($id) {} function find($id) {} }"),
    ]);
}

#[test]
fn scala_class_parameters_and_values() {
    assert_slices(&[
        (
            "src/orders/OrderService.scala",
            "class OrderService(store: OrderStore) {\n def put(id: Int): Unit = { store.save(id); store.find(id) } }",
        ),
        ("src/orders/OrderStore.scala", "class OrderStore { def save(id: Int): Unit = {}\n def find(id: Int): Unit = {} }"),
        (
            "src/billing/BillService.scala",
            "class BillService { private val store = new BillStore()\n def put(id: Int): Unit = { store.save(id); store.find(id) } }",
        ),
        ("src/billing/BillStore.scala", "class BillStore { def save(id: Int): Unit = {}\n def find(id: Int): Unit = {} }"),
    ]);
}

#[test]
fn cpp_fields_pointers_and_references() {
    assert_slices(&[
        (
            "src/orders/order_service.cpp",
            "class OrderService { OrderStore store;\n void put(int id) { store.save(id); this->store.find(id); }\n void again(OrderStore& s) { s.save(1); } };",
        ),
        ("src/orders/order_store.hpp", "class OrderStore { public: void save(int id) {} void find(int id) {} };"),
        (
            "src/billing/bill_service.cpp",
            "class BillService { BillStore* store;\n void put(int id) { store->save(id); store->find(id); } };",
        ),
        ("src/billing/bill_store.hpp", "class BillStore { public: void save(int id) {} void find(int id) {} };"),
    ]);
}

#[test]
fn ruby_instance_variables_set_from_new() {
    assert_slices(&[
        (
            "lib/orders/order_service.rb",
            "class OrderService\n  def initialize\n    @store = OrderStore.new\n  end\n  def put(id)\n    @store.save(id)\n    @store.find(id)\n  end\nend",
        ),
        ("lib/orders/order_store.rb", "class OrderStore\n  def save(id)\n  end\n  def find(id)\n  end\nend"),
        (
            "lib/billing/bill_service.rb",
            "class BillService\n  def put(id)\n    s = BillStore.new\n    s.save(id)\n    s.find(id)\n  end\nend",
        ),
        ("lib/billing/bill_store.rb", "class BillStore\n  def save(id)\n  end\n  def find(id)\n  end\nend"),
    ]);
}

#[test]
fn python_annotations_and_constructed_attributes() {
    assert_slices(&[
        (
            "app/orders/order_service.py",
            "class OrderService:\n    def __init__(self, store: OrderStore):\n        self.store = store\n    def put(self, id):\n        self.store.save(id)\n        self.store.find(id)\n",
        ),
        ("app/orders/order_store.py", "class OrderStore:\n    def save(self, id):\n        pass\n    def find(self, id):\n        pass\n"),
        (
            "app/billing/bill_service.py",
            "class BillService:\n    def __init__(self):\n        self.store = BillStore()\n    def put(self, id):\n        self.store.save(id)\n        self.store.find(id)\n",
        ),
        ("app/billing/bill_store.py", "class BillStore:\n    def save(self, id):\n        pass\n    def find(self, id):\n        pass\n"),
    ]);
}

#[test]
fn swift_typed_properties_and_constructed_values() {
    assert_slices(&[
        (
            "Sources/orders/OrderService.swift",
            "class OrderService { let store: OrderStore\n init(store: OrderStore) { self.store = store }\n func put(id: Int) { store.save(id: id); self.store.find(id: id) } }",
        ),
        ("Sources/orders/OrderStore.swift", "class OrderStore { func save(id: Int) {}\n func find(id: Int) {} }"),
        (
            "Sources/billing/BillService.swift",
            "class BillService { var store = BillStore()\n func put(id: Int) { store.save(id: id); store.find(id: id) } }",
        ),
        ("Sources/billing/BillStore.swift", "class BillStore { func save(id: Int) {}\n func find(id: Int) {} }"),
    ]);
}

#[test]
fn typescript_fields_set_to_new_values() {
    assert_slices(&[
        (
            "src/orders/order.service.ts",
            "import { OrderStore } from './order.store';\nexport class OrderService { private store = new OrderStore();\n put(id: number) { this.store.save(id); this.store.find(id); } }",
        ),
        ("src/orders/order.store.ts", "export class OrderStore { save(id: number) {} find(id: number) {} }"),
        (
            "src/billing/bill.service.ts",
            "import { BillStore } from './bill.store';\nexport class BillService { private store: BillStore;\n constructor() { this.store = new BillStore(); }\n put(id: number) { this.store.save(id); this.store.find(id); } }",
        ),
        ("src/billing/bill.store.ts", "export class BillStore { save(id: number) {} find(id: number) {} }"),
    ]);
}

#[test]
fn an_outside_type_or_an_untyped_name_adds_no_typed_edge() {
    let edges = edges_of(&[
        (
            "src/orders/OrderService.java",
            "class OrderService { private List<Integer> ids;\n void put(int id) { ids.add(id); } }",
        ),
        ("src/orders/Repo.java", "class Repo { void add(int id) {} }"),
    ]);
    assert!(
        edges.iter().all(|e| !(e.src.contains("OrderService")
            && e.confidence == "high"
            && e.dst.contains("Repo"))),
        "{edges:#?}"
    );
}

/// `to_file` gets every edge out of `from_file` that names `method`, by the receiver's type, and `wrong_file` none.
fn assert_qualified(sources: &[(&str, &str)], from_file: &str, to_file: &str, wrong_file: &str) {
    let edges = edges_of(sources);
    let out: Vec<&GEdge> = edges
        .iter()
        .filter(|e| e.src.starts_with(&format!("{from_file}#")))
        .collect();
    assert!(
        out.iter()
            .any(|e| e.dst.starts_with(&format!("{to_file}#")) && e.reason == "receiver-type"),
        "{out:#?}"
    );
    assert!(
        !out.iter()
            .any(|e| e.dst.starts_with(&format!("{wrong_file}#"))),
        "{out:#?}"
    );
}

#[test]
fn a_go_type_written_with_its_package_goes_to_that_package_not_the_same_name_beside_the_caller() {
    let sources = [
        ("api/handler.go", "package api\nimport \"x/billing\"\ntype Handler struct { bill *billing.Service }\nfunc (h *Handler) Pay(id int) { h.bill.Save(id) }"),
        ("api/service.go", "package api\ntype Service struct{}\nfunc (s *Service) Save(id int) {}"),
        ("billing/service.go", "package billing\ntype Service struct{}\nfunc (s *Service) Save(id int) {}"),
        ("shipping/service.go", "package shipping\ntype Service struct{}\nfunc (s *Service) Save(id int) {}"),
    ];
    assert_qualified(
        &sources,
        "api/handler.go",
        "billing/service.go",
        "api/service.go",
    );
}

#[test]
fn a_rust_type_written_with_its_module_path_goes_to_that_module() {
    let sources = [
        ("src/api/handler.rs", "pub struct Handler { bill: crate::billing::service::Service }\nimpl Handler { pub fn pay(&self, id: u32) { self.bill.save(id); } }"),
        ("src/api/service.rs", "pub struct Service;\nimpl Service { pub fn save(&self, id: u32) {} }"),
        ("src/billing/service.rs", "pub struct Service;\nimpl Service { pub fn save(&self, id: u32) {} }"),
        ("src/shipping/service.rs", "pub struct Service;\nimpl Service { pub fn save(&self, id: u32) {} }"),
    ];
    assert_qualified(
        &sources,
        "src/api/handler.rs",
        "src/billing/service.rs",
        "src/api/service.rs",
    );
}

fn edges_with_headers(sources: &[(&str, &str)]) -> Vec<GEdge> {
    let mut files = ParsedFiles::default();
    for (path, text) in sources {
        let spec = lang::for_source(path, text.as_bytes()).unwrap();
        files.generic.push((
            path.to_string(),
            tags::extract(spec, path, text.as_bytes()).unwrap(),
        ));
    }
    resolve(&files).0
}

#[test]
fn cpp_classes_in_h_headers_with_methods_defined_in_cpp_files_get_their_calls() {
    let sources = [
        ("src/cart/CartStore.h", "class CartStore {\npublic:\n  void save(int id);\n  void find(int id);\n};"),
        ("src/cart/CartStore.cpp", "#include \"CartStore.h\"\nvoid CartStore::save(int id) {}\nvoid CartStore::find(int id) {}"),
        ("src/bill/BillStore.h", "class BillStore {\npublic:\n  void save(int id);\n  void find(int id);\n};"),
        ("src/bill/BillStore.cpp", "#include \"BillStore.h\"\nvoid BillStore::save(int id) {}\nvoid BillStore::find(int id) {}"),
        (
            "src/cart/CartLogic.cpp",
            "#include \"CartStore.h\"\nclass CartLogic {\n  CartStore store;\npublic:\n  void put(int id) { store.save(id); CartStore* p = new CartStore(); p->find(id); CartStore local; local.find(id); }\n};",
        ),
    ];
    assert_eq!(
        lang::for_source("src/cart/CartStore.h", sources[0].1.as_bytes())
            .unwrap()
            .id,
        "cpp"
    );
    assert_eq!(
        lang::for_source("src/c/util.h", b"int add(int a, int b);")
            .unwrap()
            .id,
        "c"
    );
    let edges = edges_with_headers(&sources);
    let out: Vec<&GEdge> = edges
        .iter()
        .filter(|e| {
            e.src.starts_with("src/cart/CartLogic.cpp#")
                && !e.dst.starts_with("src/cart/CartLogic.cpp#")
        })
        .collect();
    assert!(!out.is_empty(), "{edges:#?}");
    assert!(
        out.iter().all(|e| e.dst.starts_with("src/cart/CartStore")),
        "{out:#?}"
    );
    assert!(out.iter().any(|e| e.reason == "receiver-type"), "{out:#?}");
}

fn edge_between<'e>(edges: &'e [GEdge], from_file: &str, to_file: &str) -> Option<&'e GEdge> {
    edges.iter().find(|e| {
        e.src.starts_with(&format!("{from_file}#")) && e.dst.starts_with(&format!("{to_file}#"))
    })
}

#[test]
fn a_path_call_to_an_outside_type_or_crate_is_no_guess_at_the_one_repo_symbol_of_that_name() {
    let edges = edges_of(&[
        (
            "src/parser/ast.rs",
            "pub struct Node { kids: Vec<Node> }\nimpl Node { pub fn leaf() -> Node { let s = serde_json::from_str(\"1\"); std::thread::sleep(d); Node { kids: Vec::new() } } }\n",
        ),
        (
            "src/parser/lex.rs",
            "pub fn run() { let t = crate::parser::tokens::tokenize(\"x\"); tokens::tokenize(\"y\"); }\n",
        ),
        ("src/parser/tokens.rs", "pub fn tokenize(s: &str) -> u32 { 1 }\n"),
        (
            "src/eval/env.rs",
            "pub struct Env {}\nimpl Env { pub fn new() -> Env { Env {} } pub fn from_str(s: &str) -> Env { Env {} } }\npub fn sleep(d: u32) {}\n",
        ),
    ]);
    assert!(
        edge_between(&edges, "src/parser/ast.rs", "src/eval/env.rs").is_none(),
        "{edges:#?}"
    );
    // a path through a module of the repo still finds the one function of that name
    assert!(
        edge_between(&edges, "src/parser/lex.rs", "src/parser/tokens.rs").is_some(),
        "{edges:#?}"
    );
}

#[test]
fn a_call_by_name_alone_is_never_linked_to_a_symbol_of_another_language() {
    let edges = edges_of(&[
        ("bench/compare.ts", "import { join } from 'node:path';\nexport function main() { join('a', 'b'); expect(1); }\n"),
        ("src/route_path.rs", "pub fn join(a: &str, b: &str) -> String { String::new() }\npub fn expect(x: u32) {}\n"),
        ("src/watch.rs", "pub fn tick() { wait_for(3); }\n"),
        ("bench/wait.ts", "export function wait_for(n: number) {}\n"),
    ]);
    assert!(
        edge_between(&edges, "bench/compare.ts", "src/route_path.rs").is_none(),
        "{edges:#?}"
    );
    assert!(
        edge_between(&edges, "src/watch.rs", "bench/wait.ts").is_none(),
        "{edges:#?}"
    );
}
