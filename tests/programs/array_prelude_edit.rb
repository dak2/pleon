a = [1, 2, 3, 4, 5]
p a.include?(3)
p a.include?(9)
b = [0] * 3
p b
p b.fill(7)
p [1, 2] + b
p a.reverse
p a.dup.rotate!(2)
p a.join(",")
p a.join
p a[1, 2]
p a[9, 2]
c = a.dup
p c.slice!(1, 2)
p c
c[0, 2] = [8, 9]
p c
c[0, 1] = [6, 6, 6]
p c
d = [1, 2]
d.concat([3])
p d
d.replace([4, 5])
p d
p d.clear
p "ab".to_s
p 10[1]
p ["a", "b"].join("-")
x = 0b1010
p x[1]
p x[0]
p x[-1]
p x[100]
p (-5)[100]
p (2**70)[70]
p (2**70)[3]

d = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9]
row = [10, 11, 12]
d[2, 3] = row
p d
d[7, 3] = row
p d
d[-3, 3] = [20, 21, 22]
p d
d[0, d.size] = d
p d
d[8, 5] = [30, 31]
p d
row[0] = 99
p d

d = [0, 1, 2, 3, 4]
d[3, 0] = []
p d
d[d.size, 0] = []
p d
s = ["a", "b", "c", "d"]
s[1, 2] = ["x", "y"]
p s
d[0, 2] = d
p d
