// Pins the guest XPC overlay: the XPC_TYPE_ constants and XPC_BOOL_ values
// below are Swift overlay symbols that native mode must answer with the
// x86_64 /usr/lib/swift/libswiftXPC.dylib copied into runtime/guest, while the
// xpc_ functions they are used with cross to the native libxpc.
import XPC

let dictionary = xpc_dictionary_create(nil, nil, 0)
xpc_dictionary_set_int64(dictionary, "number", 7)
xpc_dictionary_set_string(dictionary, "text", "hello")
xpc_dictionary_set_bool(dictionary, "flag", true)
xpc_dictionary_set_double(dictionary, "real", 2.5)
xpc_dictionary_set_value(dictionary, "yes", XPC_BOOL_TRUE)
xpc_dictionary_set_value(dictionary, "no", XPC_BOOL_FALSE)
print("dictionary", xpc_get_type(dictionary) == XPC_TYPE_DICTIONARY, xpc_dictionary_get_count(dictionary))
print("number", xpc_dictionary_get_int64(dictionary, "number"))
print("text", String(cString: xpc_dictionary_get_string(dictionary, "text")!))
print("flag", xpc_dictionary_get_bool(dictionary, "flag"))
print("real", xpc_dictionary_get_double(dictionary, "real"))
print("yes", xpc_dictionary_get_bool(dictionary, "yes"), "no", xpc_dictionary_get_bool(dictionary, "no"))

let array = xpc_array_create(nil, 0)
xpc_array_append_value(array, xpc_int64_create(1))
xpc_array_append_value(array, xpc_string_create("two"))
xpc_array_append_value(array, xpc_double_create(3))
xpc_array_append_value(array, xpc_uint64_create(4))
xpc_array_append_value(array, xpc_null_create())
xpc_array_append_value(array, xpc_data_create("five", 4))
print("array", xpc_get_type(array) == XPC_TYPE_ARRAY, xpc_array_get_count(array))
let types: [(String, xpc_type_t)] = [
    ("int64", XPC_TYPE_INT64), ("string", XPC_TYPE_STRING), ("double", XPC_TYPE_DOUBLE),
    ("uint64", XPC_TYPE_UINT64), ("null", XPC_TYPE_NULL), ("data", XPC_TYPE_DATA),
    ("bool", XPC_TYPE_BOOL), ("dictionary", XPC_TYPE_DICTIONARY), ("array", XPC_TYPE_ARRAY),
]
for index in 0..<xpc_array_get_count(array) {
    let type = xpc_get_type(xpc_array_get_value(array, index))
    print("element", index, types.first { $0.1 == type }?.0 ?? "unknown")
}
print("bool type", xpc_get_type(XPC_BOOL_TRUE) == XPC_TYPE_BOOL, xpc_get_type(XPC_BOOL_FALSE) == XPC_TYPE_BOOL)
print("equal", xpc_equal(xpc_dictionary_get_value(dictionary, "yes")!, XPC_BOOL_TRUE))
print("xpc overlay ok")
