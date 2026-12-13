require_relative "require/file_expand_path_lib"
p File.expand_path("/a/b/../c/./d/")
p File.expand_path("../x", "/usr/lib")
p File.expand_path("y", "/")
p File.expand_path("..", "/")
p File.expand_path("/")
p File.expand_path("a//b", "/r")
p __dir__.end_with?("/tests/classes")
p __dir__.start_with?("/")
p File.expand_path("../classes/x.gb", __dir__) == __dir__ + "/x.gb"
p File.expand_path(__dir__) == __dir__
p File.expand_path("x", ".") == File.expand_path("x")
p File.expand_path("x", "a/b") == File.expand_path("a/b/x")
p File.expand_path("")  == File.expand_path(".")
p File.expand_path("", "/x")
p File.expand_path("//a")
p File.expand_path("//")
p File.expand_path("///a/b")
p File.expand_path("a", "//host/share")
p File.expand_path("../b", "//a/c")
p File.expand_path("..", "//a")
p File.expand_path("a", "///x")
p File.expand_path("あ".b, "/r").length
p File.expand_path("あ", "/r").length
p File.expand_path("x", "/あ".b).length
p File.expand_path("x", "/あ").length
p File.expand_path("x", "あ".b).length - File.expand_path(".").length
p File.expand_path("/あ".b, "/r").length
p File.expand_path(255.chr, "/r") == "/r/" + 255.chr
begin
  File.expand_path("~nouserx/a")
rescue ArgumentError => e
  puts e.message
end
begin
  File.expand_path("a\0b")
rescue ArgumentError => e
  puts e.message
end
begin
  File.expand_path("a", "b\0c")
rescue ArgumentError => e
  puts e.message
end
begin
  File.expand_path("/a", "b\0c")
rescue ArgumentError => e
  puts e.message
end
s = begin
  File.expand_path("a\0b")
rescue ArgumentError
  "rescued"
end
p s

p lib_dir == __dir__ + "/require"
p File.expand_path("x", lib_dir) == __dir__ + "/require/x"
