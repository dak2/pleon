fs = [1.5]
fs[2] = 2.5
p fs
puts fs
bs = [true]
bs[2] = false
p bs
p bs[1]
ss = ["a"]
ss[2] = "c"
p ss
puts ss
p ss[1]
puts ss[1] == "a"
ss[1] = "b"
p ss
puts fs == fs.dup
