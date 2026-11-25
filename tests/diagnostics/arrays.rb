class Shelf
  def initialize
    @books = [1]
  end
end

a = []
b = [1, "x"]
c = [nil]
xs = [1, 2]
puts xs["0"]
xs[0] = 3
xs.fetch("0")
xs << "s"
xs.rotate
d = [1] #: Array[String]
e = [] #: Array[nil]
f = [] #: Array[Shelf]
puts f
puts [Shelf.new]
g = [[], [1]]
h = [] #: Integer
i = [] #: Array[Integer] junk
puts []
def ret_void
  return []
end
xs[0, 1, 2]
xs.first(2)
xs.pop(1)

# Names the defs above, so their errors stay errors.
[:ret_void].size
