require_relative "./util.rb"

def hello_to(name, greeting = "hello", mark: "")
  greeting + ", " + name + mark
end
