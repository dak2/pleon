p [:b, :a].sort
p [[2], [1]].sort
p [65].pack
p [65].pack("N")
format = "C*"
p [65].pack(format)
p [65].pack("C*", buffer: +"")
names = {"a" => 1}
p names.merge(b: 2)
p({a: 1}.merge(b: "two"))
p ["a"].pack("C*")
