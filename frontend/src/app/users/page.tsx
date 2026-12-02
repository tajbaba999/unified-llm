import CreateUserForm from "./create-user-form";
import UserList from "./user-list";

export default function UsersPage() {
  return (
    <main className="mx-auto w-full max-w-xl space-y-6 p-8">
      <h1 className="text-2xl font-semibold">Users</h1>
      <CreateUserForm />
      <UserList />
    </main>
  );
}
