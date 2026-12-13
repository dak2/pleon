class Statue
  def title = 1
end

class Book
  def title = "dune"
end

def show_title(n)
  n.title + n.author
end

puts show_title(Book.new)
puts show_title(Statue.new)
