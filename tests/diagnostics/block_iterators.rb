3.times
[1].each
3.times { |i, j| puts i }
[1].map { |x| puts x }
[1].select { |x| x }
puts(1) { }
3.foo { }
x = [1]
x.each { |v| w = v }
puts w
class Gate
  def open
    1
  end
end
Gate.new { |q| puts zzz }
