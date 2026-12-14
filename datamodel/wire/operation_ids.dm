/// The high 16 bits of a u32 operation ID. The low 16 bits select an
/// operation within that partition. Zero denotes an unspecified operation
/// in historical events. New assignments start at one.
/// Client and Cluster members are declared in the protocols module.
enum OperationPartition {
    Client@1
    Cluster@2
    /// Primary-authored operations are assigned in Rust.
    System@3
    /// Individual internal operations are private to the implementation.
    /// Their IDs can appear in the log but are not defined in this model.
    Internal@32768
}
