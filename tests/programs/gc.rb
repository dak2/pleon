class Node
  attr_reader :label

  def initialize(label)
    @label = label
    @next = []
  end

  def link(other)
    @next << other
    self
  end

  def size
    @next.size
  end
end

# Keeps every tenth string alive while the rest become garbage.
def churn(n)
  kept = [] #: Array[String]
  i = 0
  while i < n
    s = "item " + i.to_s
    t = "#{s} / #{i * 2}"
    kept << t if i % 10 == 0
    i += 1
  end
  kept
end

kept = churn(300)
puts kept.size
puts kept.fetch(0)
puts kept.fetch(-1)

root = Node.new("root")
i = 0
while i < 50
  child = Node.new("child " + i.to_s)
  child.link(Node.new("leaf"))
  root.link(child)
  i += 1
end
puts root.size
puts root.label + "!"

grid = [] #: Array[Array[String]]
i = 0
while i < 20
  grid << ["a" + i.to_s, "b" + i.to_s]
  i += 1
end
puts grid.fetch(19).fetch(1)
